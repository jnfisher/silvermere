// The sysop's console. Reads come from the admin API through /console/api/; every action is
// a command line run through /console/line, the same commands `silvermere sysop` takes, and
// is shown in the command drawer with its answer. Whatever a player wrote (names, reasons,
// gossip) is only ever set as text, never as HTML.
(function () {
  "use strict";
  var root = document.getElementById("console");
  if (!root) return;
  var base = root.dataset.base || "";
  var csrf = root.dataset.csrf;
  var $ = function (id) { return document.getElementById(id); };

  // ---- talking to the server ------------------------------------------------------------

  function signedOut() {
    var conn = $("conn");
    conn.textContent = "Your session has ended. ";
    var a = document.createElement("a");
    a.href = base + "/login";
    a.textContent = "Sign in again";
    conn.appendChild(a);
    conn.hidden = false;
  }

  // a background refresh does not keep the session from going idle
  function api(path, poll) {
    var headers = {};
    if (poll) headers["X-Console-Poll"] = "1";
    return fetch(base + "/console/api/" + path, { headers: headers, credentials: "same-origin" })
      .then(function (r) {
        if (r.status === 401) { signedOut(); throw new Error("signed out"); }
        return r.json();
      });
  }

  function post(url, body) {
    return fetch(base + url, {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf },
      body: JSON.stringify(body)
    }).then(function (r) {
      return r.json().then(function (j) { return { status: r.status, body: j }; });
    });
  }

  // ---- the password, again --------------------------------------------------------------

  var dialog = $("password");
  function askPassword() {
    return new Promise(function (resolve) {
      $("password-error").hidden = true;
      $("password-input").value = "";
      var form = $("password-form");
      var done = function (ok) {
        form.onsubmit = null;
        $("password-cancel").onclick = null;
        dialog.close();
        resolve(ok);
      };
      form.onsubmit = function (e) {
        e.preventDefault();
        post("/console/password", { password: $("password-input").value }).then(function (r) {
          if (r.status === 200) { done(true); return; }
          var err = $("password-error");
          err.textContent = (r.body && r.body.message) || "Not accepted.";
          err.hidden = false;
        });
      };
      $("password-cancel").onclick = function () { done(false); };
      dialog.showModal();
      $("password-input").focus();
    });
  }

  // ---- the command line ------------------------------------------------------------------

  var out = $("out");
  function print(text, cls) {
    var line = document.createElement("div");
    if (cls) line.className = cls;
    line.textContent = text;
    out.appendChild(line);
    out.scrollTop = out.scrollHeight;
  }

  // a word as the command line reads it: bare when it can be, else in double quotes
  function q(s) {
    s = String(s);
    if (/^[A-Za-z0-9._:\/@-]+$/.test(s)) return s;
    return '"' + s.replace(/\\/g, "\\\\").replace(/"/g, '\\"') + '"';
  }

  // `quiet`: the line and its answer are shown only when it fails (a line typed for a
  // watched player goes to the game, not the drawer)
  function run(line, quiet) {
    if (!quiet) print("sysop> " + line, "cmd");
    var shown = function (r) { return show(r, quiet ? line : null); };
    return post("/console/line", { line: line }).then(function (r) {
      if (r.status === 401 && r.body.error === "password") {
        return askPassword().then(function (ok) {
          if (!ok) { print("Not done: the password was not given.", "err"); return false; }
          return post("/console/line", { line: line }).then(shown);
        });
      }
      if (r.status === 401) { signedOut(); return false; }
      return shown(r);
    }).then(function (ok) { if (!quiet) refreshSoon(); return ok; });
  }

  function show(r, quietLine) {
    if (r.status === 200) {
      if (quietLine === null || quietLine === undefined) {
        // the game's own SYSOP commands answer in its colours: shown as plain text here
        print(r.body.text.replace(/\x1b\[[0-9;]*[A-Za-z]/g, "").replace(/\r/g, "").replace(/\n$/, ""), "ok");
      }
      return true;
    }
    if (quietLine) print("sysop> " + quietLine, "cmd");
    print((r.body && r.body.message) || "Failed.", "err");
    return false;
  }

  var history = [];
  var at = 0;
  $("line").addEventListener("submit", function (e) {
    e.preventDefault();
    var cmd = $("cmd").value.trim();
    if (!cmd) return;
    history.push(cmd);
    at = history.length;
    $("cmd").value = "";
    // spectate NAME (or watch NAME) opens the player's screen above
    var w = /^(?:spectate|watch)\s+(?:"([^"]+)"|'([^']+)'|(\S+))\s*(?:--type)?$/i.exec(cmd);
    if (w) {
      print("sysop> " + cmd, "cmd");
      watch(w[1] || w[2] || w[3]);
      return;
    }
    run(cmd);
  });
  $("cmd").addEventListener("keydown", function (e) {
    if (e.key === "ArrowUp" && at > 0) { at -= 1; $("cmd").value = history[at]; e.preventDefault(); }
    if (e.key === "ArrowDown") {
      at = Math.min(history.length, at + 1);
      $("cmd").value = history[at] || "";
      e.preventDefault();
    }
  });
  // on a narrow screen the drawer starts closed: it would cover half of it
  if (window.matchMedia && window.matchMedia("(max-width: 60rem)").matches) {
    $("drawer").classList.add("closed");
    $("drawer-toggle").setAttribute("aria-expanded", "false");
  }
  $("drawer-toggle").addEventListener("click", function () {
    var open = $("drawer").classList.toggle("closed");
    $("drawer-toggle").setAttribute("aria-expanded", String(!open));
  });

  // the drawer's size: drag its top edge (or use the arrow keys on it), or maximize it.
  // The height is remembered in this browser; the page leaves room under its panels for it.
  var drawer = $("drawer");
  function store(k, v) { try { if (v === null) localStorage.removeItem(k); else localStorage.setItem(k, v); } catch (e) { /* none */ } }
  function stored(k) { try { return localStorage.getItem(k); } catch (e) { return null; } }
  function clampHeight(px) { return Math.max(80, Math.min(px, window.innerHeight - 180)); }
  function setHeight(px) {
    px = clampHeight(px);
    drawer.style.setProperty("--drawer-h", px + "px");
    return px;
  }
  var saved = parseInt(stored("console.drawer-h") || "", 10);
  if (saved > 0) setHeight(saved);
  function makeRoom() {
    root.style.paddingBottom = (drawer.getBoundingClientRect().height + 24) + "px";
  }
  if (window.ResizeObserver) new ResizeObserver(makeRoom).observe(drawer);
  window.addEventListener("resize", makeRoom);
  makeRoom();

  var grip = $("drawer-grip");
  grip.addEventListener("pointerdown", function (e) {
    e.preventDefault();
    grip.setPointerCapture(e.pointerId);
    drawer.classList.add("resizing");
    var startY = e.clientY, startH = out.getBoundingClientRect().height, h = startH;
    function move(ev) { h = setHeight(startH + (startY - ev.clientY)); out.scrollTop = out.scrollHeight; }
    function up() {
      drawer.classList.remove("resizing");
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", up);
      grip.removeEventListener("pointercancel", up);
      store("console.drawer-h", String(Math.round(h)));
    }
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", up);
    grip.addEventListener("pointercancel", up);
  });
  grip.addEventListener("keydown", function (e) {
    var step = e.key === "ArrowUp" ? 40 : e.key === "ArrowDown" ? -40 : 0;
    if (!step) return;
    e.preventDefault();
    store("console.drawer-h", String(setHeight(out.getBoundingClientRect().height + step)));
  });
  grip.addEventListener("dblclick", function () { maximize(true); });

  function maximize(on) {
    drawer.classList.toggle("max", on);
    $("drawer-max").textContent = on ? "Restore" : "Maximize";
    $("drawer-max").setAttribute("aria-pressed", String(on));
    if (on) $("cmd").focus();
    out.scrollTop = out.scrollHeight;
  }
  $("drawer-max").addEventListener("click", function () { maximize(!drawer.classList.contains("max")); });
  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape" && drawer.classList.contains("max") && !$("password").open) maximize(false);
  });

  // ---- helpers for the panels ------------------------------------------------------------

  function el(tag, text, cls) {
    var e = document.createElement(tag);
    if (text !== undefined && text !== null) e.textContent = text;
    if (cls) e.className = cls;
    return e;
  }

  function when(iso) {
    if (!iso) return "until lifted";
    var d = new Date(iso);
    return "until " + d.toLocaleString();
  }

  function idle(secs) {
    var m = Math.floor(secs / 60);
    var s = secs % 60;
    return m + ":" + (s < 10 ? "0" : "") + s;
  }

  function button(text, onclick, cls) {
    var b = el("button", text, cls);
    b.type = "button";
    b.addEventListener("click", onclick);
    return b;
  }

  // ---- the state of the server -----------------------------------------------------------

  var state = { players: [], sanctions: [], ipBans: [], realmClosed: false, plan: null };
  var selected = null; // { name, ip }

  function sanctionsOf(name) {
    var n = name.toLowerCase();
    return state.sanctions.filter(function (s) {
      return (s.character || "").toLowerCase() === n || (s.username || "").toLowerCase() === n;
    });
  }

  // the rows by name, kept from one refresh to the next and updated in place, so a row
  // never vanishes under the pointer
  var rowsByName = {};
  function setCell(td, text) {
    if (td.textContent !== text) td.textContent = text;
  }
  function renderPlayers() {
    var body = $("players").tBodies[0];
    var seen = {};
    state.players.forEach(function (p) {
      var key = p.first_name.toLowerCase();
      seen[key] = true;
      var tr = rowsByName[key];
      if (!tr) {
        tr = document.createElement("tr");
        for (var i = 0; i < 9; i += 1) tr.appendChild(el("td"));
        tr.cells[1].className = "room";
        tr.cells[8].className = "flags";
        tr.tabIndex = 0;
        tr.addEventListener("click", function () { var r = findRow(key); select(r ? r.first_name : key, r && r.ip, r); });
        tr.addEventListener("keydown", function (e) {
          if (e.key === "Enter") { var r = findRow(key); select(r ? r.first_name : key, r && r.ip, r); }
        });
        rowsByName[key] = tr;
      }
      var flags = [];
      if (p.jailed) flags.push("jailed");
      if (p.muted) flags.push("muted");
      if (p.hidden) flags.push("hidden");
      setCell(tr.cells[0], (p.first_name + " " + (p.last_name || "")).trim());
      var room = tr.cells[1];
      var roomText = (p.room_name || "") + (p.room ? " " + p.room : "");
      if (room.dataset.text !== roomText) {
        room.dataset.text = roomText;
        room.title = roomText;
        room.textContent = p.room_name || "";
        if (p.room) room.appendChild(el("span", " " + p.room, "where"));
      }
      [p.level, p.class, p.race, p.gang, idle(p.idle_secs), p.ip || ""].forEach(function (v, i) {
        setCell(tr.cells[i + 2], String(v === undefined || v === null ? "" : v));
      });
      setCell(tr.cells[8], flags.join(", "));
      tr.className = selected && selected.name.toLowerCase() === key ? "here" : "";
      body.appendChild(tr); // keeps the server's order; moves the row, never rebuilds it
    });
    Object.keys(rowsByName).forEach(function (key) {
      if (!seen[key]) {
        body.removeChild(rowsByName[key]);
        delete rowsByName[key];
      }
    });
    $("count").textContent = "(" + state.players.length + ")";
    $("nobody").hidden = state.players.length > 0;
    $("st-players").textContent = String(state.players.length);
  }

  function select(name, ip, row) {
    selected = { name: name, ip: ip || null };
    $("detail").hidden = false;
    $("d-name").textContent = name;
    var meta = row
      ? "Level " + row.level + " " + row.race + " " + row.class +
        (row.gang ? ", " + row.gang : "") +
        (row.room ? " · in " + row.room_name + " (" + row.room + ")" : "") +
        " · idle " + idle(row.idle_secs) +
        (row.ip ? " · from " + row.ip : "") + " · account " + row.account
      : "Not in the realm.";
    $("d-meta").textContent = meta;
    var on = sanctionsOf(name).map(function (s) { return s.kind + " " + when(s.until); });
    $("d-flags").textContent = on.length ? "In force: " + on.join("; ") : "Nothing in force.";
    $("d-ban-ip").hidden = !selected.ip;
    $("d-watch").hidden = !row;
    renderPlayers();
  }

  function renderModeration(m) {
    state.realmClosed = m.realm.closed;
    state.sanctions = m.sanctions;
    state.ipBans = m.ip_bans;
    $("st-realm").textContent = m.realm.closed
      ? "closed" + (m.realm.reason ? " (" + m.realm.reason + ")" : "")
      : "open";
    $("st-realm").className = m.realm.closed ? "warn" : "ok";
    $("b-realm").textContent = m.realm.closed ? "Open realm" : "Close realm…";
    var list = $("sanctions");
    list.textContent = "";
    m.sanctions.forEach(function (s) {
      var who = s.character || s.username;
      var li = el("li");
      li.appendChild(el("b", s.kind + " "));
      var a = el("a", who);
      a.href = "#";
      a.addEventListener("click", function (e) { e.preventDefault(); select(who, null, findRow(who)); });
      li.appendChild(a);
      li.appendChild(el("span", " " + when(s.until) + (s.reason ? ": " + s.reason : "") + " (by " + s.by + ") "));
      var undo = { ban: "unban", jail: "release", mute: "unmute" }[s.kind];
      li.appendChild(button("Lift", function () { run(undo + " " + q(who)); }, "link"));
      list.appendChild(li);
    });
    m.ip_bans.forEach(function (b) {
      var li = el("li");
      li.appendChild(el("b", "ip "));
      li.appendChild(el("span", b.network + " " + when(b.until) + (b.reason ? ": " + b.reason : "") + " (by " + b.by + ") "));
      li.appendChild(button("Lift", function () { run("unban-ip " + q(b.network)); }, "link"));
      list.appendChild(li);
    });
    $("no-sanctions").hidden = m.sanctions.length + m.ip_bans.length > 0;
    if (selected) select(selected.name, selected.ip, findRow(selected.name));
  }

  function findRow(name) {
    var n = name.toLowerCase();
    for (var i = 0; i < state.players.length; i++) {
      if (state.players[i].first_name.toLowerCase() === n) return state.players[i];
    }
    return null;
  }

  function renderBackups(b) {
    var last = b.last;
    $("st-backup").textContent = last
      ? (last.ok ? "ok, " : "FAILED, ") + new Date(last.at).toLocaleString()
      : "none yet";
    $("st-backup").className = last && !last.ok ? "warn" : "";
    $("backup-sched").textContent = b.enabled
      ? "Daily at " + b.at + " (" + b.tz + "), keeping " + b.keep + (b.next ? "; next " + new Date(b.next).toLocaleString() : "")
      : "Scheduled backups are off (backup.enabled).";
    var list = $("backups");
    list.textContent = "";
    (b.backups || []).slice(0, 10).forEach(function (f) {
      list.appendChild(el("li", f.name + " · " + Math.round(f.bytes / 1024) + " KiB"));
    });
  }

  function renderPlan(p) {
    state.plan = p.planned;
    var plan = p.planned;
    $("st-plan").textContent = plan
      ? (plan.restart ? "restart" : "shutdown") + " in " + idle(plan.in_secs)
      : "nothing";
    $("st-plan").className = plan ? "warn" : "";
    $("b-cancel").hidden = !plan;
  }

  function refresh() {
    api("v1/who", true).then(function (w) { state.players = w.players; renderPlayers(); }).catch(function () {});
    api("v1/moderation", true).then(renderModeration).catch(function () {});
    api("v1/backup", true).then(renderBackups).catch(function () {});
    api("v1/shutdown", true).then(renderPlan).catch(function () {});
    loadMods(true);
    api("healthz", true).then(function (h) {
      $("st-health").textContent = h.status === "ok" ? "running" : "unhealthy (" + h.engine + ", " + h.persist + ")";
      $("st-health").className = h.status === "ok" ? "ok" : "warn";
    }).catch(function () {});
  }

  var soon = null;
  function refreshSoon() {
    if (soon) return;
    soon = setTimeout(function () { soon = null; refresh(); }, 400);
  }

  // ---- buttons ---------------------------------------------------------------------------

  function forPart() {
    var f = $("d-for").value;
    return f ? " --for " + f : "";
  }
  function reasonPart() {
    var r = $("d-reason").value.trim();
    return r ? " " + q(r) : "";
  }

  document.querySelectorAll("#detail [data-act]").forEach(function (b) {
    b.addEventListener("click", function () {
      if (!selected) return;
      var who = q(selected.name);
      var act = b.dataset.act;
      if (act === "close") { selected = null; $("detail").hidden = true; renderPlayers(); return; }
      if (act === "watch") { watch(selected.name); return; }
      var line = {
        kick: "kick " + who + reasonPart(),
        jail: "jail " + who + forPart() + reasonPart(),
        release: "release " + who,
        mute: "mute " + who + forPart() + reasonPart(),
        unmute: "unmute " + who,
        ban: "ban " + who + forPart() + reasonPart(),
        unban: "unban " + who,
        "ban-ip": "ban-ip " + q(selected.ip || "") + forPart() + reasonPart()
      }[act];
      if ((act === "ban" || act === "ban-ip" || act === "kick") &&
          !window.confirm("Run: " + line + " ?")) return;
      run(line);
    });
  });

  $("d-tell").addEventListener("submit", function (e) {
    e.preventDefault();
    if (!selected) return;
    run("tell " + q(selected.name) + " " + q($("d-tell-text").value)).then(function (ok) {
      if (ok) $("d-tell-text").value = "";
    });
  });

  $("find").addEventListener("submit", function (e) {
    e.preventDefault();
    var name = $("find-name").value.trim();
    if (name) select(name, null, findRow(name));
  });

  $("ban-ip").addEventListener("submit", function (e) {
    e.preventDefault();
    var net = $("ban-ip-net").value.trim();
    if (net && window.confirm("Run: ban-ip " + net + " ?")) {
      run("ban-ip " + q(net)).then(function (ok) { if (ok) $("ban-ip-net").value = ""; });
    }
  });

  $("b-realm").addEventListener("click", function () {
    if (state.realmClosed) { run("realm open"); return; }
    var reason = window.prompt("Close the realm: every player but the sysops is saved and disconnected. Reason (told to them):", "");
    if (reason === null) return;
    run("realm close" + (reason.trim() ? " " + q(reason.trim()) : ""));
  });

  $("b-backup").addEventListener("click", function () { run("backup"); });

  function plan(what) {
    var when = window.prompt("The server will " + what + " after warning the players. In how long? (90s, 5m, 1h)", "5m");
    if (when === null || !when.trim()) return;
    var msg = window.prompt("A message for the players (optional):", "");
    if (msg === null) return;
    run((what === "restart" ? "restart" : "shutdown") + " --in " + q(when.trim()) + (msg.trim() ? " " + q(msg.trim()) : ""));
  }
  $("b-restart").addEventListener("click", function () { plan("restart"); });
  $("b-shutdown").addEventListener("click", function () { plan("shut down"); });
  $("b-cancel").addEventListener("click", function () {
    run((state.plan && state.plan.restart ? "restart" : "shutdown") + " --cancel");
  });

  // ---- watching a player -----------------------------------------------------------------

  // A small terminal: 80 columns, the screen the last 24 lines, a few hundred lines kept
  // above it. It reads what the game sends: SGR colours, erase in line and screen, cursor
  // moves and positions, CR, LF, backspace, tab.
  var COLS = 80, ROWS = 24, KEEP = 500;
  var term = {
    lines: [[]], row: 0, col: 0, fg: 7, bg: 0, bold: false, esc: null, dirty: false,
    reset: function () {
      this.lines = [[]]; this.row = 0; this.col = 0; this.fg = 7; this.bg = 0; this.bold = false; this.esc = null;
      this.touch();
    },
    top: function () { return Math.max(0, this.lines.length - ROWS); },
    line: function (r) {
      while (this.lines.length <= r) this.lines.push([]);
      return this.lines[r];
    },
    style: function () { return "f" + this.fg + (this.bold ? " b" : "") + (this.bg ? " g" + this.bg : ""); },
    put: function (ch) {
      if (this.col >= COLS) { this.newline(); this.col = 0; }
      var l = this.line(this.row);
      while (l.length < this.col) l.push([" ", "f7"]);
      l[this.col] = [ch, this.style()];
      this.col += 1;
    },
    newline: function () {
      this.row += 1;
      this.line(this.row);
      var over = this.lines.length - KEEP;
      if (over > 0) { this.lines.splice(0, over); this.row -= over; }
    },
    sgr: function (params) {
      if (!params.length) params = [0];
      for (var i = 0; i < params.length; i++) {
        var n = params[i];
        if (n === 0) { this.fg = 7; this.bg = 0; this.bold = false; }
        else if (n === 1) this.bold = true;
        else if (n === 22) this.bold = false;
        else if (n >= 30 && n <= 37) this.fg = n - 30;
        else if (n === 39) this.fg = 7;
        else if (n >= 40 && n <= 47) this.bg = n - 40;
        else if (n === 49) this.bg = 0;
      }
    },
    csi: function (params, final) {
      var n = params.length ? params[0] : 0;
      var l;
      switch (final) {
        case "m": this.sgr(params); break;
        case "K":
          l = this.line(this.row);
          if (n === 2) l.length = 0; else if (n === 1) { for (var i = 0; i < this.col && i < l.length; i++) l[i] = [" ", "f7"]; } else l.length = Math.min(l.length, this.col);
          break;
        case "J":
          if (n === 2) {
            for (var k = 0; k < ROWS; k++) this.lines.push([]);
            this.row = this.lines.length - ROWS; this.col = 0;
          } else {
            l = this.line(this.row); l.length = Math.min(l.length, this.col);
            this.lines.length = this.row + 1;
          }
          break;
        case "H": case "f":
          this.row = this.top() + Math.max(1, params[0] || 1) - 1;
          this.col = Math.max(1, params[1] || 1) - 1;
          this.line(this.row);
          break;
        case "A": this.row = Math.max(this.top(), this.row - Math.max(1, n)); break;
        case "B": this.row += Math.max(1, n); this.line(this.row); break;
        case "C": this.col = Math.min(COLS - 1, this.col + Math.max(1, n)); break;
        case "D": this.col = Math.max(0, this.col - Math.max(1, n)); break;
      }
    },
    write: function (text) {
      for (var i = 0; i < text.length; i++) {
        var c = text[i];
        if (this.esc !== null) {
          this.esc += c;
          if (this.esc === "[" ) continue;
          if (this.esc[0] !== "[") { this.esc = null; continue; }
          if (/[A-Za-z]/.test(c)) {
            var body = this.esc.slice(1, -1);
            var params = body ? body.split(";").map(function (p) { return parseInt(p, 10) || 0; }) : [];
            this.csi(params, c);
            this.esc = null;
          } else if (this.esc.length > 20) this.esc = null;
          continue;
        }
        if (c === "\x1b") this.esc = "";
        else if (c === "\r") this.col = 0;
        else if (c === "\n") this.newline();
        else if (c === "\b") this.col = Math.max(0, this.col - 1);
        else if (c === "\t") this.col = Math.min(COLS - 1, (Math.floor(this.col / 8) + 1) * 8);
        else if (c === "\x07" || c < " ") continue;
        else this.put(c);
      }
      this.touch();
    },
    touch: function () {
      if (this.dirty) return;
      this.dirty = true;
      var self = this;
      requestAnimationFrame(function () { self.dirty = false; self.render(); });
    },
    render: function () {
      var pre = $("term");
      var atBottom = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 4;
      var frag = document.createDocumentFragment();
      this.lines.forEach(function (l, r) {
        var span = null, cls = null;
        for (var i = 0; i < l.length; i++) {
          if (!span || l[i][1] !== cls) {
            cls = l[i][1];
            span = el("span", "", cls);
            frag.appendChild(span);
          }
          span.textContent += l[i][0];
        }
        if (r < this.lines.length - 1) frag.appendChild(document.createTextNode("\n"));
      }, this);
      pre.textContent = "";
      pre.appendChild(frag);
      if (atBottom) pre.scrollTop = pre.scrollHeight;
    }
  };

  var watching = null; // { name, source }
  function stopWatching(why) {
    if (!watching) return;
    watching.source.close();
    $("w-state").textContent = why ? "(" + why + ")" : "";
    $("w-text").disabled = true;
    watching = null;
  }

  function watch(name) {
    stopWatching();
    term.reset();
    $("watch").hidden = false;
    $("w-name").textContent = name;
    $("w-state").textContent = "(connecting…)";
    $("w-text").disabled = false;
    var source = new EventSource(base + "/console/api/v1/players/" + encodeURIComponent(name) + "/screen");
    watching = { name: name, source: source };
    var opened = false;
    source.addEventListener("screen", function (m) {
      opened = true;
      var d = JSON.parse(m.data);
      watching.name = d.player;
      $("w-name").textContent = d.player;
      $("w-state").textContent = "(live)";
      term.write(d.text);
      print("Watching " + d.player + ".", "ok");
    });
    source.addEventListener("out", function (m) { term.write(JSON.parse(m.data).text); });
    source.addEventListener("end", function () {
      print((watching ? watching.name : name) + " left the realm.", "hint");
      stopWatching("left the realm");
    });
    source.onerror = function () {
      if (!opened) {
        print("Cannot watch " + name + ": not in the realm, or the server refused.", "err");
        stopWatching("not watching");
      } else if (source.readyState === EventSource.CLOSED) {
        stopWatching("stopped");
      }
    };
    $("watch").scrollIntoView({ block: "start", behavior: "smooth" });
    $("w-text").focus();
  }

  $("w-line").addEventListener("submit", function (e) {
    e.preventDefault();
    if (!watching) return;
    var text = $("w-text").value;
    $("w-text").value = "";
    // after --, the line is the line, even one that starts with a dash
    run("type " + q(watching.name) + (text ? " -- " + q(text) : ""), true);
  });
  $("w-stop").addEventListener("click", function () {
    stopWatching();
    $("watch").hidden = true;
  });

  // ---- the activity feed -----------------------------------------------------------------

  var feed = $("feed");
  var wanted = {};
  function readFilters() {
    document.querySelectorAll("#filters input").forEach(function (c) { wanted[c.value] = c.checked; });
  }
  readFilters();
  document.querySelectorAll("#filters input").forEach(function (c) {
    c.addEventListener("change", function () { readFilters(); applyFilters(); });
  });

  function family(kind) {
    var head = kind.split(".")[0];
    if (head === "logoff") return "login";
    if (head === "sysop") return "admin";
    if (head === "closed") return "connected";
    return head;
  }

  function applyFilters() {
    Array.prototype.forEach.call(feed.children, function (li) {
      li.hidden = !wanted[li.dataset.family];
    });
  }

  function describe(e) {
    var p = e.payload || {};
    switch (e.kind) {
      case "login": return p.name + " entered the realm" + (p.ip ? " from " + p.ip : "");
      case "logoff": return p.name + " left the realm (" + p.how + ")";
      case "death": return p.name + " died" + (e.room ? " in " + e.room.map + ":" + e.room.room : "");
      case "level": return "session " + e.session + " reached level " + p.level;
      case "connected": return "connection " + e.session + " opened";
      case "closed": return "connection " + e.session + " closed";
    }
    if (e.kind.indexOf("admin.") === 0) {
      return (p.token || "?") + ": " + p.method + " " + e.kind.slice(6) + " (" + p.status + ")" +
        (p.reason ? " — " + p.reason : "") + (p.text ? " — " + p.text : "");
    }
    if (e.kind.indexOf("auth.") === 0) {
      return e.kind.slice(5).replace(/_/g, " ") + ": " + (p.username || p.account || "") + (p.reason ? " (" + p.reason + ")" : "");
    }
    if (e.kind.indexOf("sysop.") === 0) return (p.user || "?") + ": " + e.kind.slice(6) + " " + (p.detail || "");
    return e.kind;
  }

  function addEvent(e) {
    var li = el("li");
    li.dataset.family = family(e.kind);
    li.appendChild(el("time", new Date(e.at).toLocaleTimeString()));
    li.appendChild(el("span", " " + describe(e)));
    li.hidden = !wanted[li.dataset.family];
    feed.insertBefore(li, feed.firstChild);
    while (feed.children.length > 300) feed.removeChild(feed.lastChild);
  }

  function listen() {
    // unnamed frames: one handler hears every kind
    var es = new EventSource(base + "/console/api/v1/events?plain=1");
    es.onmessage = function (m) {
      try {
        var e = JSON.parse(m.data);
        addEvent(e);
        if (e.kind !== "level" && e.kind.indexOf("auth.") !== 0) refreshSoon();
      } catch (err) { /* a frame that is not an event */ }
    };
    es.onerror = function () { lost(); };
    es.onopen = function () { found(); };
  }

  // ---- losing the server (a restart) -----------------------------------------------------

  var waiting = null;
  function lost() {
    if (waiting) return;
    $("conn").textContent = "The server is not answering (restarting?). Reconnecting…";
    $("conn").hidden = false;
    waiting = setInterval(function () {
      api("healthz", true).then(function (h) {
        if (h.status === "ok") found();
      }).catch(function () {});
    }, 2000);
  }
  function found() {
    if (!waiting) return;
    clearInterval(waiting);
    waiting = null;
    $("conn").hidden = true;
    print("The server is back.", "ok");
    refresh();
  }

  // ---- mods ------------------------------------------------------------------------------

  // A pack goes up as the request body itself, with what to do with it in the query; the
  // answer is the mod's record (or, on a failure, the record with error_code).
  var mod = { file: null, files: null, record: null };

  function upload(path, file, query) {
    return fetch(base + "/console/api/v1/mods/" + path + "?" + query, {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/octet-stream", "X-CSRF-Token": csrf },
      body: file
    }).then(answer);
  }

  function postApi(path) {
    return fetch(base + "/console/api/" + path, {
      method: "POST",
      credentials: "same-origin",
      headers: { "X-CSRF-Token": csrf }
    }).then(answer);
  }

  function answer(r) {
    return r.json().catch(function () { return {}; }).then(function (j) { return { status: r.status, body: j }; });
  }

  // runs `call` again once the password is given, when the server asks for it
  function withPassword(call) {
    return call().then(function (r) {
      if (r.status === 401 && r.body.error === "password") {
        return askPassword().then(function (ok) {
          if (!ok) return { status: 0, body: { message: "Not done: the password was not given." } };
          return call();
        });
      }
      if (r.status === 401) { signedOut(); throw new Error("signed out"); }
      return r;
    });
  }

  function modQuery() {
    var parts = ["name=" + encodeURIComponent(mod.file.name),
      "existing=" + encodeURIComponent($("mod-existing").value)];
    var only = $("mod-only").value.trim();
    if (only) parts.push("only=" + encodeURIComponent(only));
    (mod.files || []).forEach(function (f) { parts.push("file=" + encodeURIComponent(f)); });
    return parts.join("&");
  }

  var STATUS = {
    preview: "would change",
    unchanged: "changes nothing: the world has it already",
    applied: "applied",
    failed: "FAILED: nothing was changed",
    rolled_back: "FAILED and rolled back: the world is as it was",
    rollback_failed: "FAILED: the rollback failed too, the world may have changed; restore the backup",
    undone: "undone"
  };

  function failure(r) {
    var b = r.body || {};
    if (b.status) return b; // a record with its error
    return { error: b.message || b.error || ("Failed (" + r.status + ")."), status: "failed" };
  }

  function showMod(rec, previewing) {
    mod.record = rec;
    $("mod-report").hidden = false;
    $("mod-title").textContent = (rec.source || mod.file && mod.file.name || "mod") + ": " + (STATUS[rec.status] || rec.status);
    var meta = [];
    if (rec.id) meta.push(rec.id);
    if (rec.at && rec.status !== "preview") meta.push(new Date(rec.at).toLocaleString());
    if (rec.by) meta.push("by " + rec.by);
    if (rec.existing === "skip") meta.push("records it already had were kept");
    if (rec.only && rec.only.length) meta.push("only " + rec.only.join(", "));
    if (rec.backup) meta.push("backup " + rec.backup);
    if (rec.undone) meta.push("undone " + new Date(rec.undone.at).toLocaleString() + " by " + rec.undone.by);
    $("mod-meta").textContent = meta.join(" · ");
    $("mod-error").hidden = !rec.error;
    $("mod-error").textContent = rec.error || "";

    // the packs: with a zip of several, pick which go in
    var packs = $("mod-packs");
    packs.textContent = "";
    var all = (rec.packs || []).map(function (p) { return { name: p.file, on: true, info: p.info }; })
      .concat((rec.left_out || []).map(function (n) { return { name: n, on: false }; }));
    if (all.length > 1 && previewing) {
      var box = el("fieldset", null, "packs");
      box.appendChild(el("legend", "Files in it, applied in this order (undo files are left out unless ticked)"));
      all.forEach(function (p) {
        var l = el("label");
        var c = el("input");
        c.type = "checkbox";
        c.value = p.name;
        c.checked = p.on;
        l.appendChild(c);
        l.appendChild(document.createTextNode(" " + p.name));
        box.appendChild(l);
      });
      box.appendChild(button("Preview these", function () {
        var picked = [];
        box.querySelectorAll("input:checked").forEach(function (c) { picked.push(c.value); });
        if (!picked.length) return;
        mod.files = picked;
        preview();
      }));
      packs.appendChild(box);
    } else if (all.length) {
      var p = el("p", null, "meta");
      p.textContent = "Files: " + (rec.packs || []).map(function (x) {
        return x.file + (x.info && x.info.nmr_version ? " (NMR " + x.info.nmr_version + ")" : "");
      }).join(", ") + ((rec.left_out || []).length ? "; left out: " + rec.left_out.join(", ") : "");
      packs.appendChild(p);
    }

    var steps = $("mod-steps");
    steps.textContent = "";
    (rec.steps || []).forEach(function (s) {
      steps.appendChild(el("li", (s.ok ? "✓ " : "✗ ") + s.step + (s.detail ? ": " + s.detail : ""), s.ok ? "" : "warn"));
    });

    var body = $("mod-counts").tBodies[0];
    body.textContent = "";
    Object.keys(rec.counts || {}).forEach(function (t) {
      var c = rec.counts[t];
      var tr = el("tr");
      [t, c.added, c.updated, c.unchanged, c.skipped].forEach(function (v) { tr.appendChild(el("td", String(v))); });
      body.appendChild(tr);
    });
    $("mod-counts").hidden = !body.rows.length;

    var warn = $("mod-warnings");
    warn.textContent = "";
    (rec.warnings || []).forEach(function (w) { warn.appendChild(el("li", w, "warn")); });

    renderChanges(rec.changes || []);

    var readme = (rec.readmes || [])[0];
    $("mod-readme-box").hidden = !readme;
    $("mod-readme").textContent = readme ? (rec.readmes.length > 1 ? readme[0] + "\n\n" : "") + readme[1] : "";

    var changing = (rec.changes || []).some(function (c) { return c.kind === "added" || c.kind === "updated"; });
    $("mod-apply").hidden = !(previewing && rec.status === "preview" && changing);
    $("mod-undo").hidden = !(rec.id && rec.status === "applied");
  }

  // the first few hundred changes; the CLI's `silvermere mod report ID --fields` has all
  var SHOWN = 400;
  function renderChanges(changes) {
    var list = $("mod-changes");
    list.textContent = "";
    var moving = changes.filter(function (c) { return c.kind !== "unchanged"; });
    $("mod-nchanges").textContent = "(" + moving.length + (changes.length > moving.length ? ", and " + (changes.length - moving.length) + " unchanged" : "") + ")";
    moving.slice(0, SHOWN).forEach(function (c) {
      var li = el("li", null, c.kind);
      li.appendChild(el("b", c.kind + " "));
      li.appendChild(document.createTextNode(c.table + " " + c.key + (c.name ? " " + c.name : "")));
      if (c.fields && c.fields.length) {
        var ul = el("ul");
        c.fields.forEach(function (f) {
          ul.appendChild(el("li", f.field + ": " + JSON.stringify(f.before) + " → " + JSON.stringify(f.after)));
        });
        li.appendChild(ul);
      }
      list.appendChild(li);
    });
    if (moving.length > SHOWN) list.appendChild(el("li", "… and " + (moving.length - SHOWN) + " more: silvermere mod report shows them all.", "hint"));
  }

  function preview() {
    if (!mod.file) return;
    $("mod-title").textContent = "Reading " + mod.file.name + "…";
    $("mod-report").hidden = false;
    upload("preview", mod.file, modQuery()).then(function (r) {
      if (r.status === 401) { signedOut(); return; }
      if (r.status !== 200) { showMod(failure(r), false); return; }
      showMod(r.body, true);
    }).catch(function (e) { showMod({ status: "failed", error: String(e) }, false); });
  }

  $("mod-form").addEventListener("submit", function (e) {
    e.preventDefault();
    var f = $("mod-file").files[0];
    if (!f) return;
    mod.file = f;
    mod.files = null;
    preview();
  });

  $("mod-apply").addEventListener("click", function () {
    var rec = mod.record;
    if (!rec || !mod.file) return;
    var n = (rec.changes || []).filter(function (c) { return c.kind === "added" || c.kind === "updated"; }).length;
    if (!window.confirm("Apply " + mod.file.name + "? It changes " + n + " records. The database is backed up first and the game reloads; players stay connected.")) return;
    $("mod-apply").disabled = true;
    print("sysop> (console) apply mod " + mod.file.name, "cmd");
    withPassword(function () { return upload("apply", mod.file, modQuery()); }).then(function (r) {
      var rec2 = r.status === 200 ? r.body : failure(r);
      showMod(rec2, false);
      print(mod.file.name + ": " + (STATUS[rec2.status] || rec2.status) + (rec2.error ? ": " + rec2.error : ""), r.status === 200 ? "ok" : "err");
      loadMods();
    }).catch(function () {}).then(function () { $("mod-apply").disabled = false; });
  });

  $("mod-undo").addEventListener("click", function () {
    var rec = mod.record;
    if (!rec || !rec.id) return;
    if (!window.confirm("Undo " + rec.source + "? Its records are put back as they were before it, after a backup, and the game reloads.")) return;
    var go = function (force) {
      return withPassword(function () {
        return postApi("v1/mods/" + encodeURIComponent(rec.id) + "/undo" + (force ? "?force=true" : ""));
      });
    };
    print("sysop> (console) undo mod " + rec.id, "cmd");
    go(false).then(function (r) {
      if (r.status === 409 && r.body.error_code === "later_mods" &&
          window.confirm((r.body.error || "A later mod changed some of the same records.") + "\n\nUndo it anyway? Those records go back to how they were before " + rec.source + ".")) {
        return go(true);
      }
      return r;
    }).then(function (r) {
      var rec2 = r.status === 200 ? r.body : failure(r);
      if (r.status !== 200) {
        if (r.body && r.body.status) {
          showMod(rec2, false);
        } else {
          $("mod-error").hidden = false;
          $("mod-error").textContent = rec2.error || "Not undone.";
        }
        print(rec.id + ": " + (rec2.error || "not undone"), "err");
        loadMods();
        return;
      }
      showMod(rec2, false);
      print(rec.id + ": undone", "ok");
      loadMods();
    }).catch(function () {});
  });

  $("mod-close").addEventListener("click", function () {
    $("mod-report").hidden = true;
    mod.record = null;
  });

  function loadMods(poll) {
    return api("v1/mods", poll).then(function (m) {
      var list = $("mods");
      list.textContent = "";
      var mods = m.mods || [];
      $("no-mods").hidden = mods.length > 0;
      $("mods-count").textContent = mods.length ? "(" + mods.length + ")" : "";
      mods.slice(0, 20).forEach(function (r) {
        var li = el("li");
        var a = el("a", r.source);
        a.href = "#";
        a.addEventListener("click", function (e) {
          e.preventDefault();
          api("v1/mods/" + encodeURIComponent(r.id)).then(function (full) { showMod(full, false); });
        });
        li.appendChild(a);
        var n = 0;
        Object.keys(r.counts || {}).forEach(function (t) { n += r.counts[t].added + r.counts[t].updated; });
        li.appendChild(document.createTextNode(" · " + (STATUS[r.status] || r.status) + " · " + n + " records · " +
          new Date(r.at).toLocaleString() + " · " + r.by));
        if (r.status === "failed" || r.status === "rolled_back" || r.status === "rollback_failed") li.className = "warn";
        list.appendChild(li);
      });
    }).catch(function () {});
  }

  // who stands where changes without an event: the player list is read every 3 seconds
  // while the page is in view, the rest every 15
  function refreshPlayers() {
    if (document.hidden) return;
    api("v1/who", true).then(function (w) { state.players = w.players; renderPlayers(); }).catch(function () {});
  }
  refresh();
  listen();
  setInterval(refresh, 15000);
  setInterval(refreshPlayers, 3000);
  print("Signed in. Type help for the commands.", "hint");
})();
