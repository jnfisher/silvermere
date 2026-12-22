//! The login gate: `silvermere-auth`'s login and signup dialogue in front of the engine
//! (T-021).
//!
//! Every connection is opened in the engine at once (it holds a session id from the
//! start, so the session cap and the admin `who` see it), but its lines go to a login
//! task of its own until the dialogue ends in a login. The task then loads the account's
//! character and the gate sends the engine `EngineInput::LoggedIn`; from then on the
//! lines go to the engine. `R` at the BBS menu shim brings the dialogue back
//! ([`GateControl::ReturnToLogin`]). The account is released from the one-session rule when
//! the connection drops or returns to the login.
//!
//! A connection from the rlogin port (`server.rlogin_bind`) skips the dialogue: the BBS
//! that opened it has said who is calling ([`SessionEvent::Rlogin`]), and that account is
//! logged in at once, made on the first visit when signup is open. Only an account with
//! the `door` flag is logged in this way: the BBS's names are not ours. The
//! gender comes from the BBS when it sends `M` or `F` as the client user, and is asked
//! otherwise. `R` at the menu shim closes such a connection, which takes the caller back
//! to the BBS.

use std::collections::HashMap;
use std::sync::Arc;

use silvermere_auth::login::{EchoMode as AuthEcho, LoginConfig, Output, Refusal};
use silvermere_auth::{
    Account, AuthMsg, LoginDialogue, LoginService, Perm, Role, Sex, State, SystemClock,
    has_permission, has_role,
};
use silvermere_db::Db;
use silvermere_engine::state::login::Login;
use silvermere_engine::{AccountRef, ConnId};
use silvermere_net::{
    EchoMode, RloginHello, SessionCommand, SessionEvent, SessionId as NetId, cp437,
};
use silvermere_types::ids::AccountId;
use tokio::sync::mpsc;

/// The login service the gate uses: the database's accounts, the system clock.
pub type Service = LoginService<Arc<Db>, SystemClock>;

/// What the gate passes on to the engine bridge.
#[derive(Debug)]
pub enum GateEvent {
    /// A transport event for a connection the engine reads.
    Net(SessionEvent),
    /// The dialogue logged the connection's user in.
    LoggedIn(Box<Login>),
}

/// What the engine side asks of the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateControl {
    /// `R` at the BBS menu shim: run the dialogue on this connection again.
    ReturnToLogin(ConnId),
    /// A login is taking this account over (`net.login_takeover`): close the connection
    /// logged on to it, as a hang-up would.
    Evict(AccountId),
}

/// The login service's [`Evict`](silvermere_auth::login::Evict): asks the gate to close
/// the connection that holds the account.
pub struct GateEvict(pub mpsc::UnboundedSender<GateControl>);

impl silvermere_auth::login::Evict for GateEvict {
    fn evict(&self, account: AccountId) {
        let _ = self.0.send(GateControl::Evict(account));
    }
}

/// The net crate's connection number, as the engine's [`ConnId`].
pub fn conn_id(id: NetId) -> ConnId {
    ConnId(u64::from(id.0))
}

struct Conn {
    net: NetId,
    tx: Option<mpsc::Sender<SessionCommand>>,
    /// Lines for the running login task, while there is one.
    login: Option<mpsc::UnboundedSender<String>>,
    /// The account once logged in, to release at the end.
    account: Option<AccountId>,
    /// The caller an rlogin client named; the connection never sees the dialogue.
    rlogin: Option<RloginHello>,
    /// The address the connection comes from.
    peer: Option<std::net::IpAddr>,
}

/// Everything the gate needs besides its channels.
pub struct GateDeps {
    pub service: Arc<Service>,
    pub db: Arc<Db>,
    pub config: LoginConfig,
    /// Whether MajorMUD Plus is on (`game.addons` at start-up): its registry is read at
    /// login only then, so a login without the add-on leaves the session to read on demand.
    pub plus: bool,
    /// How long the dialogue waits for a line before closing the connection; `None` for
    /// no limit (`net.login_timeout_secs = 0`).
    pub login_timeout: Option<std::time::Duration>,
    /// The IP bans: a telnet login that finishes after its address was banned is closed.
    pub ip_filter: Option<Arc<dyn silvermere_net::IpFilter>>,
}

/// Runs the gate until the transport side closes.
pub async fn run(
    mut net: mpsc::Receiver<(NetId, SessionEvent)>,
    mut registry: mpsc::UnboundedReceiver<(NetId, mpsc::Sender<SessionCommand>)>,
    registry_out: mpsc::UnboundedSender<(NetId, mpsc::Sender<SessionCommand>)>,
    events_out: mpsc::Sender<(NetId, GateEvent)>,
    mut control: mpsc::UnboundedReceiver<GateControl>,
    deps: GateDeps,
) {
    let deps = Arc::new(deps);
    let mut conns: HashMap<ConnId, Conn> = HashMap::new();
    let (done_tx, mut done) = mpsc::unbounded_channel::<(ConnId, Box<Login>)>();
    loop {
        tokio::select! {
            Some(entry) = registry.recv() => {
                if !register(&mut conns, &registry_out, entry) {
                    return;
                }
            }
            Some((cid, mut login)) = done.recv() => {
                let Some(conn) = conns.get_mut(&cid) else {
                    // the connection went away while the character was loading: nobody will
                    // ever log this account off
                    deps.service.online().release(login.account.id);
                    continue;
                };
                conn.login = None;
                // banned while at the login prompt (the ban closes those already in the realm)
                if conn.rlogin.is_none()
                    && let (Some(filter), Some(peer)) = (&deps.ip_filter, conn.peer)
                    && filter.refuses(peer)
                {
                    tracing::info!(%peer, "login from a banned address closed");
                    deps.service.online().release(login.account.id);
                    if let Some(tx) = &conn.tx {
                        let _ = tx.try_send(SessionCommand::Close);
                    }
                    continue;
                }
                conn.account = Some(login.account.id);
                login.peer = conn.peer;
                if events_out.send((conn.net, GateEvent::LoggedIn(login))).await.is_err() {
                    return;
                }
            }
            Some(ctl) = control.recv() => match ctl {
                GateControl::Evict(id) => evict(&conns, id),
                GateControl::ReturnToLogin(cid) => {
                    let Some(conn) = conns.get_mut(&cid) else { continue };
                    if let Some(id) = conn.account.take() {
                        deps.service.online().release(id);
                    }
                    if conn.rlogin.is_some() {
                        // back to the BBS that sent the caller, not to a password prompt
                        if let Some(tx) = &conn.tx {
                            let _ = tx.try_send(SessionCommand::Close);
                        }
                        continue;
                    }
                    if let Some(tx) = conn.tx.clone() {
                        conn.login = Some(spawn_login(cid, tx, deps.clone(), done_tx.clone()));
                    }
                }
            },
            ev = net.recv() => {
                let Some((net_id, ev)) = ev else { return };
                // The transport registers a connection before its first event; take
                // what is queued so `Connected` finds the session's sender.
                while let Ok(entry) = registry.try_recv() {
                    if !register(&mut conns, &registry_out, entry) {
                        return;
                    }
                }
                let cid = conn_id(net_id);
                let conn = conns.entry(cid).or_insert_with(|| Conn {
                    net: net_id, tx: None, login: None, account: None, rlogin: None, peer: None,
                });
                match ev {
                    SessionEvent::Line(bytes) => {
                        if let Some(lines) = &conn.login {
                            // the dialogue runs the line now: its CR echo goes ahead of the reply
                            if let Some(tx) = &conn.tx {
                                let _ = tx.try_send(SessionCommand::LineStarted);
                            }
                            if lines.send(cp437::decode(&bytes)).is_ok() {
                                continue;
                            }
                            conn.login = None;
                        }
                        if events_out.send((net_id, GateEvent::Net(SessionEvent::Line(bytes)))).await.is_err() {
                            return;
                        }
                    }
                    SessionEvent::Rlogin(hello) => {
                        conn.rlogin = Some(hello);
                    }
                    SessionEvent::Peer(ip) => {
                        conn.peer = Some(ip);
                    }
                    SessionEvent::Connected(caps) => {
                        if let Some(tx) = conn.tx.clone() {
                            conn.login = Some(match &conn.rlogin {
                                Some(hello) => spawn_rlogin(cid, tx, hello.clone(), deps.clone(), done_tx.clone()),
                                None => spawn_login(cid, tx, deps.clone(), done_tx.clone()),
                            });
                        }
                        if events_out.send((net_id, GateEvent::Net(SessionEvent::Connected(caps)))).await.is_err() {
                            return;
                        }
                    }
                    SessionEvent::Disconnect(reason) => {
                        if let Some(conn) = conns.remove(&cid)
                            && let Some(id) = conn.account
                        {
                            deps.service.online().release(id);
                        }
                        if events_out.send((net_id, GateEvent::Net(SessionEvent::Disconnect(reason)))).await.is_err() {
                            return;
                        }
                    }
                    other => {
                        if events_out.send((net_id, GateEvent::Net(other))).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// Closes the connection logged on to `account` for a takeover: it is told why, then
/// closed as a hang-up would close it. The account is released when its `Disconnect`
/// comes back, which is what the takeover waits for.
fn evict(conns: &HashMap<ConnId, Conn>, account: AccountId) {
    let held = conns.values().find(|c| c.account == Some(account));
    let Some(tx) = held.and_then(|c| c.tx.as_ref()) else {
        // not logged on through a connection the gate knows (its character may still be
        // loading): the takeover times out and says so
        tracing::info!(
            account = account.0,
            "takeover: no connection holds the account"
        );
        return;
    };
    tracing::info!(
        account = account.0,
        "takeover: closing the account's other connection"
    );
    let text = silvermere_text::cp437::encode(&AuthMsg::TakenOver.text());
    let _ = tx.try_send(SessionCommand::Write(text));
    let _ = tx.try_send(SessionCommand::Close);
}

/// Keeps a new connection's command sender and passes it on to the output bridge.
fn register(
    conns: &mut HashMap<ConnId, Conn>,
    registry_out: &mpsc::UnboundedSender<(NetId, mpsc::Sender<SessionCommand>)>,
    (net_id, tx): (NetId, mpsc::Sender<SessionCommand>),
) -> bool {
    let conn = conns.entry(conn_id(net_id)).or_insert_with(|| Conn {
        net: net_id,
        tx: None,
        login: None,
        account: None,
        rlogin: None,
        peer: None,
    });
    conn.tx = Some(tx.clone());
    registry_out.send((net_id, tx)).is_ok()
}

fn spawn_login(
    cid: ConnId,
    tx: mpsc::Sender<SessionCommand>,
    deps: Arc<GateDeps>,
    done: mpsc::UnboundedSender<(ConnId, Box<Login>)>,
) -> mpsc::UnboundedSender<String> {
    let (lines_tx, lines) = mpsc::unbounded_channel();
    tokio::spawn(login_task(cid, tx, lines, deps, done));
    lines_tx
}

/// One connection's dialogue: the prompts, each line answered through the login
/// service, and on success the account's character read and handed to the gate.
async fn login_task(
    cid: ConnId,
    tx: mpsc::Sender<SessionCommand>,
    mut lines: mpsc::UnboundedReceiver<String>,
    deps: Arc<GateDeps>,
    done: mpsc::UnboundedSender<(ConnId, Box<Login>)>,
) {
    let mut dialogue = LoginDialogue::new(deps.config.clone());
    if !apply(&tx, deps.service.start(&mut dialogue)).await {
        return;
    }
    loop {
        let line = match deps.login_timeout {
            Some(limit) => match tokio::time::timeout(limit, lines.recv()).await {
                Ok(line) => line,
                Err(_) => {
                    tracing::info!(?cid, "login dialogue idle too long; closing");
                    let _ = tx.send(SessionCommand::Close).await;
                    return;
                }
            },
            None => lines.recv().await,
        };
        let Some(line) = line else { return };
        match deps.service.drive(&mut dialogue, &line).await {
            Ok(out) => {
                // A dialogue that finished has claimed its account (`Service::drive`). From
                // here on, whoever leaves without handing the login to the gate releases it,
                // or the account stays "already logged on" for good.
                let claimed = match dialogue.state() {
                    State::Done(id) => Some(*id),
                    _ => None,
                };
                if !apply(&tx, out).await {
                    if let Some(id) = claimed {
                        deps.service.online().release(id);
                    }
                    return;
                }
                // the line is answered: the input typed behind it may be taken
                let _ = tx.send(SessionCommand::LineDone).await;
            }
            Err(e) => {
                tracing::error!(%e, ?cid, "login failed");
                let _ = tx.send(SessionCommand::Close).await;
                return;
            }
        }
        if matches!(dialogue.state(), State::Done(_)) {
            let Some(account) = dialogue.into_account() else {
                return;
            };
            let id = account.id;
            match login_for(&deps.db, account, deps.plus).await {
                Ok(login) => {
                    if done.send((cid, Box::new(login))).is_err() {
                        deps.service.online().release(id);
                    }
                }
                Err(e) => {
                    tracing::error!(%e, ?cid, "loading the character failed");
                    deps.service.online().release(id);
                    let _ = tx.send(SessionCommand::Close).await;
                }
            }
            return;
        }
    }
}

fn spawn_rlogin(
    cid: ConnId,
    tx: mpsc::Sender<SessionCommand>,
    hello: RloginHello,
    deps: Arc<GateDeps>,
    done: mpsc::UnboundedSender<(ConnId, Box<Login>)>,
) -> mpsc::UnboundedSender<String> {
    let (lines_tx, lines) = mpsc::unbounded_channel();
    tokio::spawn(rlogin_task(cid, tx, lines, hello, deps, done));
    lines_tx
}

/// An rlogin connection's login: the named account, or a new one, straight in.
async fn rlogin_task(
    cid: ConnId,
    tx: mpsc::Sender<SessionCommand>,
    mut lines: mpsc::UnboundedReceiver<String>,
    hello: RloginHello,
    deps: Arc<GateDeps>,
    done: mpsc::UnboundedSender<(ConnId, Box<Login>)>,
) {
    let account = match rlogin_account(cid, &tx, &mut lines, &hello, &deps).await {
        Ok(Some(account)) => account,
        Ok(None) => return,
        Err(e) => {
            tracing::error!(%e, ?cid, "rlogin failed");
            let _ = tx.send(SessionCommand::Close).await;
            return;
        }
    };
    let id = account.id;
    match login_for(&deps.db, account, deps.plus).await {
        Ok(login) => {
            if done.send((cid, Box::new(login))).is_err() {
                deps.service.online().release(id);
            }
        }
        Err(e) => {
            tracing::error!(%e, ?cid, "loading the character failed");
            deps.service.online().release(id);
            let _ = tx.send(SessionCommand::Close).await;
        }
    }
}

/// The account an rlogin caller is logged in to, claimed; `None` when the caller was
/// refused (the reason sent and the connection closing) or left.
async fn rlogin_account(
    cid: ConnId,
    tx: &mpsc::Sender<SessionCommand>,
    lines: &mut mpsc::UnboundedReceiver<String>,
    hello: &RloginHello,
    deps: &GateDeps,
) -> anyhow::Result<Option<Account>> {
    let user = hello.user();
    // twice at most: a first visit whose name another connection created meanwhile logs
    // in to that account
    for _ in 0..2 {
        match deps.service.trusted_login(user).await? {
            Ok(account) => return Ok(Some(*account)),
            Err(Refusal::AlreadyOnline) if deps.config.takeover => {
                return match ask_takeover(cid, tx, lines, deps).await {
                    None => Ok(None),
                    Some(false) => refuse(tx, AuthMsg::DuplicateLogin).await,
                    Some(true) => match deps.service.trusted_take_over(user).await? {
                        Ok(account) => Ok(Some(*account)),
                        Err(Refusal::AlreadyOnline) => refuse(tx, AuthMsg::TakeoverFailed).await,
                        Err(Refusal::Locked { minutes }) => {
                            refuse(tx, AuthMsg::AccountLocked { minutes }).await
                        }
                        Err(Refusal::RealmClosed(reason)) => {
                            refuse(tx, AuthMsg::realm_closed(&reason)).await
                        }
                        Err(_) => refuse(tx, AuthMsg::RloginRefused).await,
                    },
                };
            }
            Err(Refusal::AlreadyOnline) => return refuse(tx, AuthMsg::DuplicateLogin).await,
            Err(Refusal::Locked { minutes }) => {
                return refuse(tx, AuthMsg::AccountLocked { minutes }).await;
            }
            Err(Refusal::NotDoorAccount) => {
                tracing::info!(?cid, user, "rlogin named an account without the door flag");
                return refuse(tx, AuthMsg::RloginRefused).await;
            }
            Err(Refusal::RealmClosed(reason)) => {
                return refuse(tx, AuthMsg::realm_closed(&reason)).await;
            }
            // the door's callers are never banned here: the BBS manages its own users
            Err(Refusal::Banned(_)) => return refuse(tx, AuthMsg::RloginRefused).await,
            Err(Refusal::InvalidCredentials | Refusal::NoPassword) => {}
        }
        // a first visit while the realm is closed: no new account
        if let Some(reason) = deps.service.realm().closed() {
            return refuse(tx, AuthMsg::realm_closed(&reason)).await;
        }
        if !deps.config.open_signup {
            return refuse(tx, AuthMsg::SignupClosed).await;
        }
        if silvermere_auth::account::validate_username(user).is_err()
            || silvermere_auth::account::is_new(user)
        {
            tracing::info!(?cid, user, "rlogin name is not a valid username");
            return refuse(tx, AuthMsg::SignupUsernameInvalid).await;
        }
        let sex = match hello.sex() {
            Some('F') => Sex::Female,
            Some(_) => Sex::Male,
            None => match ask_sex(cid, tx, lines, deps).await {
                Some(sex) => sex,
                None => return Ok(None),
            },
        };
        if let Some(account) = deps.service.trusted_signup(user, sex).await? {
            return Ok(Some(account));
        }
    }
    refuse(tx, AuthMsg::DuplicateLogin).await
}

/// The one question of a first rlogin visit; `None` when the caller left or idled out.
async fn ask_sex(
    cid: ConnId,
    tx: &mpsc::Sender<SessionCommand>,
    lines: &mut mpsc::UnboundedReceiver<String>,
    deps: &GateDeps,
) -> Option<Sex> {
    let mut first = true;
    loop {
        let mut out = Vec::new();
        if !first {
            out.push(Output::Text(AuthMsg::SignupGenderInvalid));
        }
        first = false;
        out.push(Output::Text(AuthMsg::SignupGenderPrompt));
        if !apply(tx, out).await {
            return None;
        }
        let line = match deps.login_timeout {
            Some(limit) => match tokio::time::timeout(limit, lines.recv()).await {
                Ok(line) => line,
                Err(_) => {
                    tracing::info!(?cid, "rlogin signup idle too long; closing");
                    let _ = tx.send(SessionCommand::Close).await;
                    return None;
                }
            },
            None => lines.recv().await,
        }?;
        let _ = tx.send(SessionCommand::LineDone).await;
        if let Some(sex) = Sex::from_answer(line.trim()) {
            return Some(sex);
        }
    }
}

/// The takeover question for a door caller whose account is already logged on
/// (`net.login_takeover`): `Some(true)` for Y, `Some(false)` for N, `None` when the caller
/// left or idled out.
async fn ask_takeover(
    cid: ConnId,
    tx: &mpsc::Sender<SessionCommand>,
    lines: &mut mpsc::UnboundedReceiver<String>,
    deps: &GateDeps,
) -> Option<bool> {
    let mut msg = AuthMsg::TakeoverPrompt;
    loop {
        if !apply(tx, vec![Output::Text(msg)]).await {
            return None;
        }
        let line = match deps.login_timeout {
            Some(limit) => match tokio::time::timeout(limit, lines.recv()).await {
                Ok(line) => line,
                Err(_) => {
                    tracing::info!(?cid, "rlogin takeover question idle too long; closing");
                    let _ = tx.send(SessionCommand::Close).await;
                    return None;
                }
            },
            None => lines.recv().await,
        }?;
        let _ = tx.send(SessionCommand::LineDone).await;
        match line.trim().chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('Y') => return Some(true),
            Some('N') => return Some(false),
            _ => msg = AuthMsg::TakeoverQuestion,
        }
    }
}

/// Sends `msg` and closes; nothing was claimed.
async fn refuse(
    tx: &mpsc::Sender<SessionCommand>,
    msg: AuthMsg,
) -> anyhow::Result<Option<Account>> {
    apply(tx, vec![Output::Text(msg), Output::Close]).await;
    Ok(None)
}

/// The engine's view of a logged-in account, with its character and kept records.
async fn login_for(db: &Db, account: Account, plus: bool) -> anyhow::Result<Login> {
    // The four reads are independent, so they run concurrently (`sanctions` follows).
    // The profile and evil points are read even with no character: `create_player`
    // restores the account's next character from them (`newchar::begin`). The
    // description is the add-on's login gate read.
    let characters = db.characters();
    let profiles = db.profiles();
    let evil_repo = db.evil_points();
    let descriptions = db.descriptions();
    let (character, profile, evil_points, description) = tokio::try_join!(
        characters.by_account(account.id),
        profiles.get(account.id),
        evil_repo.get(account.id),
        descriptions.get(account.id),
    )?;
    let character = character.map(|row| Box::new(row.character));
    // the registry is read with the character only when the add-on is on; otherwise the
    // session leaves it unloaded, so `None` is never mistaken for "no row" if it needs one
    let registry = match character.as_deref() {
        Some(character) if plus => db.registries().get(&character.firstname).await?,
        _ => None,
    };
    let registry_loaded = plus && character.is_some();
    Ok(Login {
        account: AccountRef {
            id: account.id,
            username: account.username.clone(),
            sysop: has_role(&account, Role::Sysop),
            gameop: has_role(&account, Role::GameOp),
            sex: account.sex.as_byte(),
        },
        character,
        profile,
        evil_points,
        description,
        registry,
        registry_loaded,
        may_gossip: has_permission(&account, Perm::Gossip),
        may_auction: has_permission(&account, Perm::Auction),
        sysop_keys: sysop_keys(&account),
        peer: None,
        sanctions: sanctions(db, account.id).await?,
    })
}

/// The sysop's mute and jail on `account`: a mute in force, and the jail even when it has
/// ended, so the next entry to the realm lets the player out.
async fn sanctions(
    db: &Db,
    account: AccountId,
) -> anyhow::Result<silvermere_engine::moderation::Sanctions> {
    use silvermere_db::repo::SanctionKind;
    use silvermere_engine::moderation::{Sanction, Sanctions};
    let now = jiff::Timestamp::now();
    let mut out = Sanctions::default();
    for s in db.moderation().of(account).await? {
        let held = Sanction {
            until: s.until.map(|t| t.as_second()),
            reason: s.reason.clone(),
        };
        match s.kind {
            SanctionKind::Mute if s.active_at(now) => out.mute = Some(held),
            SanctionKind::Jail => out.jail = Some(held),
            _ => {}
        }
    }
    Ok(out)
}

/// The `SYS_*` INI keys and the developer gate the account holds, as the engine names
/// them (T-055).
pub fn sysop_keys(account: &Account) -> silvermere_engine::commands::sysop::Keys {
    use silvermere_engine::commands::sysop::Key;
    Perm::ALL
        .iter()
        .copied()
        .filter(|p| has_permission(account, *p))
        .filter_map(|p| Key::from_ini_name(p.ini_name()))
        .collect()
}

/// Sends the dialogue's outputs to the session; `false` once it asked to close.
async fn apply(tx: &mpsc::Sender<SessionCommand>, out: Vec<Output>) -> bool {
    for o in out {
        let cmd = match o {
            Output::Raw(bytes) => SessionCommand::Write(bytes),
            Output::Text(m) => SessionCommand::Write(silvermere_text::cp437::encode(&m.text())),
            // MBBSEmu's `wid = 0xFF`: one `*` per byte with no practical limit
            // (`docs/auth.md`).
            Output::SetEcho(AuthEcho::Secure { ch }) => {
                SessionCommand::SetEcho(EchoMode::Secure { ch, width: 0xFF })
            }
            Output::SetEcho(AuthEcho::On) => SessionCommand::SetEcho(EchoMode::On),
            Output::Close => {
                let _ = tx.send(SessionCommand::Close).await;
                return false;
            }
            // `LoginService::drive` answers every request itself.
            Output::Request(_) => continue,
        };
        if tx.send(cmd).await.is_err() {
            return false;
        }
    }
    true
}

/// No gate: every event goes to the engine as it comes (a server started without a
/// database, [`crate::serve_world`]).
pub async fn pass_through(
    mut net: mpsc::Receiver<(NetId, SessionEvent)>,
    mut registry: mpsc::UnboundedReceiver<(NetId, mpsc::Sender<SessionCommand>)>,
    registry_out: mpsc::UnboundedSender<(NetId, mpsc::Sender<SessionCommand>)>,
    events_out: mpsc::Sender<(NetId, GateEvent)>,
) {
    loop {
        tokio::select! {
            Some(entry) = registry.recv() => {
                if registry_out.send(entry).is_err() {
                    return;
                }
            }
            ev = net.recv() => {
                let Some((id, ev)) = ev else { return };
                if events_out.send((id, GateEvent::Net(ev))).await.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use silvermere_auth::{AccountStore, NewAccount, RoleSet, Sex};
    use silvermere_db::TestDb;
    use silvermere_engine::{
        Caps, ConnId, Engine, EngineInput, EngineOutput, SeededRng, SystemClock, World,
        clear_player,
    };
    use silvermere_types::config::GameConfig;
    use silvermere_types::enums::{MessageLevel, StatlineMode};
    use silvermere_types::flags::{PlayerFlags, PlayerSettings};
    use silvermere_types::ids::RoomKey;
    use silvermere_types::records::{EvilRecord, PermanentRecord};

    async fn an_account(db: &Db, name: &str) -> silvermere_auth::Account {
        <Db as AccountStore>::insert(
            db,
            &NewAccount {
                username: name.to_owned(),
                password_hash: String::new(),
                email: None,
                sex: Sex::Male,
                roles: RoleSet::empty(),
            },
            jiff::Timestamp::now(),
        )
        .await
        .expect("account")
    }

    fn kept_profile(userid: &str) -> PermanentRecord {
        PermanentRecord {
            userid: userid.into(),
            deathdate: 0,
            palette: 0,
            msglevel: MessageLevel::High,
            settings: PlayerSettings::empty(),
            pagemax: 0,
            hairlen: 0,
            haircol: 0,
            eyecol: 0,
            statline: StatlineMode::Full,
            fasttalk: 0,
            verbose: 0,
            exp: 0,
            firstname: "Kept".into(),
            lastname: String::new(),
            flags: PlayerFlags::empty(),
            statfmt: String::new(),
            gossmax: 0,
            auctmax: 0,
            daybyte: 0,
            expbil: 0,
            exprem: 2500,
        }
    }

    fn kept_evil(userid: &str) -> EvilRecord {
        EvilRecord {
            userid: userid.into(),
            evil: 21,
        }
    }

    fn a_character(userid: &str, firstname: &str) -> silvermere_types::records::Character {
        let mut c = clear_player();
        c.userid = userid.into();
        c.firstname = firstname.into();
        c
    }

    // T-021: the gate reads the character, the kept profile and the evil points in the
    // same login.
    #[tokio::test]
    async fn login_for_reads_the_kept_records() {
        let t = TestDb::sqlite_temp().await.expect("test database");
        let db = t.db().clone();
        let account = an_account(&db, "aldric").await;
        let id = account.id;
        let profile = kept_profile("aldric");
        let evil = kept_evil("aldric");
        db.profiles().put(id, &profile).await.unwrap();
        db.evil_points().put(id, &evil).await.unwrap();
        db.characters()
            .insert(id, &a_character("aldric", "Aldric"))
            .await
            .unwrap();

        let login = login_for(&db, account, false).await.expect("login");
        assert!(login.character.is_some());
        assert_eq!(login.profile, Some(profile));
        assert_eq!(login.evil_points, Some(evil));
    }

    // No character yet (a new account, or a dead character's successor): piecemeal creation
    // still needs both kept records.
    #[tokio::test]
    async fn login_for_reads_the_kept_records_without_a_character() {
        let t = TestDb::sqlite_temp().await.expect("test database");
        let db = t.db().clone();
        let account = an_account(&db, "aldric").await;
        let id = account.id;
        let profile = kept_profile("aldric");
        let evil = kept_evil("aldric");
        db.profiles().put(id, &profile).await.unwrap();
        db.evil_points().put(id, &evil).await.unwrap();

        let login = login_for(&db, account, false).await.expect("login");
        assert!(login.character.is_none());
        assert_eq!(login.profile, Some(profile));
        assert_eq!(login.evil_points, Some(evil));
    }

    #[tokio::test]
    async fn login_for_reads_no_records_when_none_are_kept() {
        let t = TestDb::sqlite_temp().await.expect("test database");
        let db = t.db().clone();
        let account = an_account(&db, "aldric").await;

        let login = login_for(&db, account, false).await.expect("login");
        assert!(login.profile.is_none());
        assert!(login.evil_points.is_none());
    }

    // The regression the change exists for: the snapshot leaves the maps empty, so only
    // the login can fill them after a restart.
    #[tokio::test]
    async fn a_restart_keeps_the_records_for_the_next_login() {
        let t = TestDb::sqlite_temp().await.expect("test database");
        let db = t.db().clone();
        let account = an_account(&db, "aldric").await;
        let id = account.id;
        let profile = kept_profile("aldric");
        let evil = kept_evil("aldric");
        db.profiles().put(id, &profile).await.unwrap();
        db.evil_points().put(id, &evil).await.unwrap();

        let mut snapshot = crate::bridge::load_snapshot(&db).await.expect("snapshot");
        assert!(snapshot.profiles.is_empty());
        assert!(snapshot.evil_points.is_empty());
        let config = GameConfig::default();
        for (_, room) in World::special_rooms(&config) {
            snapshot
                .rooms
                .push(silvermere_engine::world::blank::clear_room(RoomKey::new(
                    1, room,
                )));
        }
        let world = World::load(config, 8, snapshot, 0).expect("world");
        let (tx, rx) = std::sync::mpsc::channel();
        let mut engine = Engine::new(world, SystemClock, SeededRng::new(1), tx);
        engine.handle(EngineInput::Connected {
            conn: ConnId(1),
            caps: Caps::default(),
        });
        let session = rx
            .try_iter()
            .find_map(|o| match o {
                EngineOutput::Opened { id, .. } => Some(id),
                _ => None,
            })
            .expect("opened");

        let login = login_for(&db, account, false).await.expect("login");
        engine.handle(EngineInput::LoggedIn {
            id: session,
            login: Box::new(login),
        });
        assert_eq!(engine.world.profiles.get(&id), Some(&profile));
        assert_eq!(engine.world.evil_points.get(&id), Some(&evil));
    }
}
