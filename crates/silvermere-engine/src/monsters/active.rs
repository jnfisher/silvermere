//! The active monsters: the slot map, the monster numbers with their free list,
//! `remove_active_monster` and the write-behind of `active_monsters`.
//!
//! Active monsters are numbered: numbers freed by dead or removed monsters go on a free
//! list and a new monster gets the oldest of them, else one above the last number issued.
//! The records live in a [`slotmap::SlotMap`] with an index by number, and the free list
//! is a [`FreeList`] rebuilt at load. Clients never see the
//! numbers, but the database rows do, so they are kept.
//!
//! The `MonsterCache` sweeps and `dirty` flags become [`PersistRequest`]s: an upsert when
//! a monster is generated, a delete when it is removed, and the 60 s sweep
//! ([`save_active_monsters`]) upserts every monster changed since its last write.

use std::cell::{Ref, RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use silvermere_types::flags::ActiveMonsterFlags;
use silvermere_types::ids::{ActiveMonsterId, MonsterNo, RoomKey};
use silvermere_types::records::ActiveMonster;

use super::cache::{Lookup, MonsterCache};
use crate::event_loop::{EngineOutput, PersistRequest};
use crate::world::{ActiveSlot, World};

/// `NOACTNUM`: the number of a monster without a WCCACMSR record.
pub const NOACTNUM: ActiveMonsterId = ActiveMonsterId(65535);

/// The free list of active-monster numbers: freed numbers go in at the head, the oldest
/// is handed out from the tail.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FreeList {
    /// Head (newest) at the front, tail (oldest) at the back.
    free: VecDeque<ActiveMonsterId>,
    /// The last number issued, or the highest loaded number before the first allocation.
    last: i32,
    /// Whether the first allocation still has to read the highest active number.
    lazy: bool,
}

impl FreeList {
    /// The free list rebuilt at load, the last number issued being the highest in use:
    /// every number from 1 below the highest that has no record, lowest at the tail
    /// (reused first). 65535 is never listed.
    pub fn build<'a>(in_use: impl Iterator<Item = &'a ActiveMonsterId>) -> Self {
        let used: std::collections::BTreeSet<i32> = in_use.map(|n| n.0).collect();
        let last = used.iter().copied().max().unwrap_or(0).max(0);
        let mut free = VecDeque::new();
        for n in 1..last.min(super::MAXACTMONS) {
            if !used.contains(&n) && n != NOACTNUM.0 {
                free.push_front(ActiveMonsterId(n));
            }
        }
        Self {
            free,
            last,
            lazy: true,
        }
    }

    /// The first allocation reads the highest active number at that time.
    fn start(&mut self, highest: i32) {
        if self.lazy {
            self.lazy = false;
            self.last = highest.max(0);
        }
    }

    /// A new monster's number: the oldest freed number, else one above the last issued.
    /// The sentinel 65535 is not a monster number and is skipped.
    pub fn take(&mut self) -> ActiveMonsterId {
        if let Some(n) = self.free.pop_back() {
            // a high freed number must not leave `last` below a number now in use, or
            // the next fresh allocation would repeat it
            self.last = self.last.max(n.0);
            return n;
        }
        self.last += 1;
        if self.last == NOACTNUM.0 {
            self.last += 1;
        }
        ActiveMonsterId(self.last)
    }

    /// Puts a freed number at the head (as [`remove_active_monster`] does).
    pub fn give_back(&mut self, n: ActiveMonsterId) {
        if n.0 > 0 && n != NOACTNUM && !self.free.contains(&n) {
            self.free.push_front(n);
        }
    }

    /// The numbers waiting, head first.
    pub fn waiting(&self) -> impl Iterator<Item = ActiveMonsterId> + '_ {
        self.free.iter().copied()
    }
}

/// A monster pushed out of the cache.
#[derive(Debug, Clone)]
enum Eviction {
    /// It had changed: the record as written then.
    Written(Box<ActiveMonster>),
    /// It had not: it is read back as last written.
    Kept(ActiveMonsterId),
}

/// The active monsters: the records, an index by number, the free list and the copy of
/// each record as last written (what the save sweep compares against).
#[derive(Debug, Clone, Default)]
pub struct ActiveMonsters {
    slots: slotmap::SlotMap<ActiveSlot, ActiveMonster>,
    by_number: BTreeMap<ActiveMonsterId, ActiveSlot>,
    /// The number allocator.
    pub numbers: FreeList,
    saved: BTreeMap<ActiveMonsterId, ActiveMonster>,
    /// Monsters the game marked changed (`dirty`) since they were last written, whatever
    /// their record holds now: a wounded monster that regenerates is marked even when it
    /// is back to the hit points written.
    marked: RefCell<BTreeSet<ActiveMonsterId>>,
    /// The monsters pushed out of the cache and not yet written back, as they were then:
    /// the game writes a changed one the moment it is pushed out, so later changes to it
    /// (read back in) are changes again.
    evictions: RefCell<Vec<Eviction>>,
    /// Monsters changed without being marked changed (the game sets a few fields that
    /// way): the record that counts as unchanged until it is next written or pushed out.
    quiet: RefCell<BTreeMap<ActiveMonsterId, ActiveMonster>>,
    /// Monsters pushed out unchanged and read into the cache again since: each is read
    /// back as written before it is next changed.
    reread: RefCell<Vec<ActiveMonsterId>>,
    /// Which monsters the monster cache holds: what the background passes walk
    /// (T-086). A look-up by number ([`Self::by_number`]) changes it, so it sits behind a
    /// `RefCell`.
    cache: RefCell<MonsterCache>,
}

impl std::ops::Deref for ActiveMonsters {
    type Target = slotmap::SlotMap<ActiveSlot, ActiveMonster>;

    fn deref(&self) -> &Self::Target {
        &self.slots
    }
}

impl std::ops::IndexMut<ActiveSlot> for ActiveMonsters {
    fn index_mut(&mut self, slot: ActiveSlot) -> &mut ActiveMonster {
        self.apply_rereads();
        &mut self.slots[slot]
    }
}

impl std::ops::Index<ActiveSlot> for ActiveMonsters {
    type Output = ActiveMonster;

    fn index(&self, slot: ActiveSlot) -> &ActiveMonster {
        &self.slots[slot]
    }
}

impl ActiveMonsters {
    /// The monsters of a snapshot: all of them as last written, the free list built.
    /// Sentinel 65535 records are ignored: it is not a monster.
    pub fn load(monsters: &[ActiveMonster]) -> Self {
        let mut out = Self::default();
        for m in monsters {
            if m.number == NOACTNUM {
                continue;
            }
            out.insert(m.clone());
            out.saved.insert(m.number, m.clone());
        }
        out.numbers = FreeList::build(out.by_number.keys());
        out
    }

    /// Adds a record (its number already chosen); a record with the same number is
    /// replaced.
    pub fn insert(&mut self, m: ActiveMonster) -> ActiveSlot {
        if let Some(old) = self.by_number.get(&m.number).copied() {
            self.slots.remove(old);
        }
        let n = m.number;
        let slot = self.slots.insert(m);
        self.by_number.insert(n, slot);
        slot
    }

    /// Takes a record out by slot.
    pub fn remove(&mut self, slot: ActiveSlot) -> Option<ActiveMonster> {
        let m = self.slots.remove(slot)?;
        if self.by_number.get(&m.number) == Some(&slot) {
            self.by_number.remove(&m.number);
        }
        Some(m)
    }

    /// The record, mutable, by slot.
    pub fn get_mut(&mut self, slot: ActiveSlot) -> Option<&mut ActiveMonster> {
        self.apply_rereads();
        self.slots.get_mut(slot)
    }

    /// Every record, mutable.
    pub fn values_mut(&mut self) -> slotmap::basic::ValuesMut<'_, ActiveSlot, ActiveMonster> {
        self.apply_rereads();
        self.slots.values_mut()
    }

    /// Every record with its slot, mutable.
    pub fn iter_mut(&mut self) -> slotmap::basic::IterMut<'_, ActiveSlot, ActiveMonster> {
        self.apply_rereads();
        self.slots.iter_mut()
    }

    /// The slot of active monster `n`.
    pub fn slot_of(&self, n: ActiveMonsterId) -> Option<ActiveSlot> {
        let slot = *self.by_number.get(&n)?;
        // a record whose number was changed in place is found by a scan
        if self.slots.get(slot).is_some_and(|m| m.number == n) {
            return Some(slot);
        }
        self.slots
            .iter()
            .find(|(_, m)| m.number == n)
            .map(|(k, _)| k)
    }

    /// A look-up by number: the record, with the monster read into the cache
    /// ([`Self::touch`]). Code that works on a record it already has uses
    /// [`Self::peek`].
    pub fn by_number(&self, n: ActiveMonsterId) -> Option<&ActiveMonster> {
        if n == NOACTNUM {
            return None;
        }
        self.touch(n);
        self.peek(n)
    }

    /// A look-up by number, mutable.
    pub fn by_number_mut(&mut self, n: ActiveMonsterId) -> Option<&mut ActiveMonster> {
        if n == NOACTNUM {
            return None;
        }
        self.touch(n);
        self.peek_mut(n)
    }

    /// Each monster pushed out unchanged and read in again since, as written: the game
    /// reads it from the file, so what changed without counting before is lost and what
    /// changes after is kept.
    fn apply_rereads(&mut self) {
        let reread = std::mem::take(self.reread.get_mut());
        for n in reread {
            self.evictions
                .get_mut()
                .retain(|e| !matches!(e, Eviction::Kept(k) if *k == n));
            let Some(was) = self.written(n) else {
                continue;
            };
            if let Some(slot) = self.slot_of(n)
                && let Some(m) = self.slots.get_mut(slot)
            {
                *m = was;
            }
        }
    }

    /// The record, leaving the cache as it is (a monster already in the cache, or a
    /// record in hand).
    pub fn peek(&self, n: ActiveMonsterId) -> Option<&ActiveMonster> {
        self.slots.get(self.slot_of(n)?)
    }

    /// The record, mutable, leaving the cache as it is.
    pub fn peek_mut(&mut self, n: ActiveMonsterId) -> Option<&mut ActiveMonster> {
        self.apply_rereads();
        let slot = self.slot_of(n)?;
        self.slots.get_mut(slot)
    }

    /// The cache walk of a look-up by number: see [`MonsterCache::get`].
    pub fn touch(&self, n: ActiveMonsterId) -> Lookup {
        self.touch_raw(n.0 as u32)
    }

    /// [`Self::touch`] with a raw 32-bit number, for callers that
    /// pass a number cut to 16 bits and sign-extended.
    pub fn touch_raw(&self, monnum: u32) -> Lookup {
        // the sentinel is not a monster: it is never read into the cache
        if monnum == NOACTNUM.0 as u32 {
            self.note_evictions();
            return Lookup::Missing;
        }
        let exists = i32::try_from(monnum)
            .ok()
            .is_some_and(|n| self.slot_of(ActiveMonsterId(n)).is_some());
        let found = self.cache.borrow_mut().get(monnum, exists);
        if matches!(found, Lookup::Loaded(_)) {
            let n = ActiveMonsterId(monnum as i32);
            let kept = self
                .evictions
                .borrow()
                .iter()
                .any(|e| matches!(e, Eviction::Kept(k) if *k == n));
            if kept {
                self.reread.borrow_mut().push(n);
            }
        }
        self.note_evictions();
        found
    }

    /// The monsters the cache pushed out since the last call, noted as they are now.
    /// Monster `n` as last written: the latest write still to be sent, or the copy
    /// written before.
    fn written(&self, n: ActiveMonsterId) -> Option<ActiveMonster> {
        let evictions = self.evictions.borrow();
        let pending = evictions.iter().rev().find_map(|e| match e {
            Eviction::Written(m) if m.number == n => Some((**m).clone()),
            _ => None,
        });
        pending.or_else(|| self.saved.get(&n).cloned())
    }

    fn note_evictions(&self) {
        // a monster read in again and not changed since is as written: what it holds from
        // before it was pushed out is read back at its next change
        let as_read = |n: ActiveMonsterId| -> Option<(bool, ActiveMonster)> {
            if self.reread.borrow().contains(&n) {
                let was = self.written(n)?;
                Some((self.marked.borrow().contains(&n), was))
            } else {
                let m = self.peek(n)?.clone();
                Some((self.is_dirty(n), m))
            }
        };
        let evicted = self.cache.borrow_mut().take_evicted();
        for n in evicted {
            let Some((dirty, m)) = as_read(n) else {
                continue;
            };
            // pushed out again: the read back waiting for it is the eviction's now
            self.reread.borrow_mut().retain(|r| *r != n);
            self.quiet.borrow_mut().remove(&n);
            let e = if dirty {
                self.marked.borrow_mut().remove(&n);
                Eviction::Written(Box::new(m))
            } else {
                Eviction::Kept(n)
            };
            self.evictions.borrow_mut().push(e);
        }
        // written back in place: a changed one counts as written, as it is now
        let flushed = self.cache.borrow_mut().take_flushed();
        for n in flushed {
            let Some((dirty, m)) = as_read(n) else {
                continue;
            };
            if dirty {
                self.quiet.borrow_mut().remove(&n);
                self.marked.borrow_mut().remove(&n);
                self.evictions
                    .borrow_mut()
                    .push(Eviction::Written(Box::new(m)));
            }
        }
    }

    /// The cache.
    pub fn cache(&self) -> Ref<'_, MonsterCache> {
        self.cache.borrow()
    }

    /// The cache, to change.
    pub fn cache_mut(&self) -> RefMut<'_, MonsterCache> {
        self.cache.borrow_mut()
    }

    /// Marks active monster `n` changed (`dirty`) until it is next written.
    pub fn mark_dirty(&mut self, n: ActiveMonsterId) {
        self.marked.get_mut().insert(n);
    }

    /// Changes active monster `n` without marking it changed, as the game does for a few
    /// fields: a monster unchanged before is unchanged after, and the change is lost if
    /// it is pushed out of the cache before something else changes it.
    pub fn set_quietly(&mut self, n: ActiveMonsterId, change: impl FnOnce(&mut ActiveMonster)) {
        let clean = !self.is_dirty(n);
        let Some(m) = self.peek_mut(n) else { return };
        change(m);
        if clean {
            let m = m.clone();
            self.quiet.get_mut().insert(n, m);
        }
    }

    /// Has active monster `n` changed since it was last written? Marked, or its record
    /// differs from the copy written; the slow pass's `lastupd` and `lastdir`, the
    /// fought and area-targeted flags, and the knocked-down rounds and flag do not count:
    /// the game sets them without marking the record changed.
    pub fn is_dirty(&self, n: ActiveMonsterId) -> bool {
        let Some(now) = self.peek(n) else {
            return false;
        };
        if self.marked.borrow().contains(&n) {
            return true;
        }
        // read in again and not changed since: as written
        if self.reread.borrow().contains(&n) {
            return false;
        }
        // written when it was pushed out of the cache, if it was since
        let evictions = self.evictions.borrow();
        let written = evictions.iter().rev().find_map(|e| match e {
            Eviction::Written(m) if m.number == n => Some(&**m),
            _ => None,
        });
        let quiet = self.quiet.borrow();
        quiet
            .get(&n)
            .or(written)
            .or(self.saved.get(&n))
            .is_none_or(|was| {
                let mut was = was.clone();
                was.lastupd = now.lastupd;
                was.lastdir = now.lastdir;
                for quiet in [ActiveMonsterFlags::FOUGHT, ActiveMonsterFlags::TARGETED] {
                    was.flags.set(quiet, now.flags.contains(quiet));
                }
                was.downrounds = now.downrounds;
                was.flags.set(
                    ActiveMonsterFlags::DOWN,
                    now.flags.contains(ActiveMonsterFlags::DOWN),
                );
                *now != was
            })
    }

    /// The numbers in use, in number order.
    pub fn numbers_in_use(&self) -> Vec<ActiveMonsterId> {
        let mut v: Vec<ActiveMonsterId> = self.slots.values().map(|m| m.number).collect();
        v.sort_unstable();
        v
    }

    /// The next active-monster number, reading the highest active number first on the
    /// first allocation after a load.
    pub fn take_number(&mut self) -> ActiveMonsterId {
        if self.numbers.lazy {
            let highest = self
                .by_number
                .last_key_value()
                .map_or(0, |(n, _)| n.0.max(0));
            self.numbers.start(highest);
        }
        self.numbers.take()
    }
}

/// Queues a persistence request.
pub(crate) fn persist(world: &mut World, req: PersistRequest) {
    world.outbox.push(EngineOutput::Persist(req));
}

/// Drops every save in `outbox[from..]` that a later save of the same row in that range
/// overwrites (T-113). A room state, an active monster, a known monster's live part, a
/// shop's stock and an item's copies in play are written whole, so the last save of a
/// row leaves what all of them in order leave; the others keep their places. What the
/// store holds once the outbox is written does not change, only the number of writes.
pub fn coalesce_saves(outbox: &mut Vec<EngineOutput>, from: usize) {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Row {
        Room(RoomKey),
        Active(ActiveMonsterId),
        Known(MonsterNo),
        Shop(silvermere_types::ids::ShopNo),
        Item(silvermere_types::ids::ItemNo),
    }
    let row = |o: &EngineOutput| match o {
        EngineOutput::Persist(PersistRequest::RoomState(s)) => Some(Row::Room(s.key)),
        EngineOutput::Persist(PersistRequest::ActiveMonster(m)) => Some(Row::Active(m.number)),
        EngineOutput::Persist(PersistRequest::MonsterState { number, .. }) => {
            Some(Row::Known(*number))
        }
        EngineOutput::Persist(PersistRequest::ShopStock { shop, .. }) => Some(Row::Shop(*shop)),
        EngineOutput::Persist(PersistRequest::ItemActive { item, .. }) => Some(Row::Item(*item)),
        _ => None,
    };
    let from = from.min(outbox.len());
    let mut seen = std::collections::BTreeSet::new();
    let mut keep = vec![true; outbox.len() - from];
    for (i, o) in outbox[from..].iter().enumerate().rev() {
        if let Some(r) = row(o)
            && !seen.insert(r)
        {
            keep[i] = false;
        }
    }
    let mut i = 0;
    outbox.retain(|_| {
        let k = i < from || keep[i - from];
        i += 1;
        k
    });
}

/// Writes active monster `n` now (insert or update) and notes it as saved.
pub fn save_active_monster(world: &mut World, n: ActiveMonsterId) {
    if n.0 <= 0 || n == NOACTNUM || !world.active_monsters.is_dirty(n) {
        return;
    }
    let Some(m) = world.active_monsters.peek(n).cloned() else {
        return;
    };
    world.active_monsters.saved.insert(n, m.clone());
    world.active_monsters.marked.get_mut().remove(&n);
    world.active_monsters.quiet.get_mut().remove(&n);
    persist(world, PersistRequest::ActiveMonster(Box::new(m)));
}

/// The monsters the cache pushed out since the last call are written back as they were
/// then, when they had changed. One that had not is read back as written: what changed
/// without counting (the slow pass's `lastupd` and `lastdir`, the fought flag, a quiet
/// change) is lost.
pub fn write_back_evicted(world: &mut World) {
    world.active_monsters.apply_rereads();
    world.active_monsters.note_evictions();
    let evictions = std::mem::take(world.active_monsters.evictions.get_mut());
    for e in evictions {
        match e {
            Eviction::Written(m) => {
                if m.number.0 <= 0 || m.number == NOACTNUM {
                    continue;
                }
                world.active_monsters.saved.insert(m.number, (*m).clone());
                persist(world, PersistRequest::ActiveMonster(m));
            }
            Eviction::Kept(n) => {
                // read back as written: what changed without counting is lost
                let Some(was) = world.active_monsters.saved.get(&n).cloned() else {
                    continue;
                };
                if let Some(m) = world.active_monsters.peek_mut(n) {
                    *m = was;
                }
            }
        }
    }
}

/// The 60 s sweep: every active monster that
/// changed since it was last written is upserted.
pub fn save_active_monsters(world: &mut World) {
    let changed: Vec<ActiveMonsterId> = world
        .active_monsters
        .values()
        .filter(|m| world.active_monsters.is_dirty(m.number))
        .map(|m| m.number)
        .collect();
    for n in changed {
        save_active_monster(world, n);
    }
}

/// Writes a room's live state.
pub fn save_room(world: &mut World, room: RoomKey) {
    if let Some(s) = world.room_state.get(&room) {
        let req = PersistRequest::RoomState(Box::new(s.clone()));
        persist(world, req);
    }
}

/// Writes a known monster's live part (`curalive`, `killed_at`).
pub fn save_known_monster(world: &mut World, n: MonsterNo) {
    if let Some(k) = world.monsters.get(&n) {
        let req = PersistRequest::MonsterState {
            number: n,
            curalive: k.curalive,
            killed_at: k.killed_at,
        };
        persist(world, req);
    }
}

/// Puts a monster in the first free slot of the room's list without writing the room:
/// for a caller that also updates the room's counters before saving it once.
pub(crate) fn add_monster_to_room_unsaved(
    world: &mut World,
    room: RoomKey,
    n: ActiveMonsterId,
) -> Option<usize> {
    let s = world.room_state.get_mut(&room)?;
    let i = s.monsters.iter().position(|m| m.0 == 0)?;
    s.monsters[i] = n;
    Some(i)
}

/// Puts a monster in the first free slot of the room's list; `None` when the room is
/// unknown or full.
pub fn add_monster_to_room(world: &mut World, room: RoomKey, n: ActiveMonsterId) -> Option<usize> {
    let i = add_monster_to_room_unsaved(world, room, n)?;
    save_room(world, room);
    Some(i)
}

/// Takes a monster out of the room's list: the slot it was in.
pub fn take_monster_from_room(
    world: &mut World,
    room: RoomKey,
    n: ActiveMonsterId,
) -> Option<usize> {
    let i = {
        let s = world.room_state.get_mut(&room)?;
        let i = s.monsters.iter().position(|m| *m == n)?;
        s.monsters[i] = ActiveMonsterId(0);
        i
    };
    save_room(world, room);
    Some(i)
}

/// The monster leaves the game without a kill. Its generating room (and that room's controlling
/// room) count one fewer, it leaves its room's list, its known monster counts one fewer
/// alive (and with `settime` notes now as its kill time), its record is deleted and its
/// number goes to the head of the free list.
pub fn remove_active_monster(world: &mut World, n: ActiveMonsterId, settime: bool) {
    if n == NOACTNUM {
        return;
    }
    let Some(slot) = world.active_monsters.slot_of(n) else {
        return;
    };
    let Some(mon) = world.active_monsters.get(slot).cloned() else {
        return;
    };
    let genkey = RoomKey {
        map: mon.map,
        room: mon.genroom,
    };
    if let Some(ctl) = world.room(genkey).map(|r| r.ctlroom) {
        let mut changed = false;
        if let Some(s) = world.room_state.get_mut(&genkey)
            && s.nummonsters > 0
        {
            s.nummonsters -= 1;
            changed = true;
        }
        if ctl.0 != 0 {
            // the controlling room is the room itself or another of the same map
            let c = RoomKey {
                map: mon.map,
                room: ctl,
            };
            if c == genkey {
                if let Some(s) = world.room_state.get_mut(&genkey)
                    && s.areacount > 0
                {
                    s.areacount -= 1;
                    changed = true;
                }
            } else if let Some(s) = world.room_state.get_mut(&c)
                && s.areacount > 0
            {
                s.areacount -= 1;
                save_room(world, c);
            }
        }
        if changed {
            save_room(world, genkey);
        }
    }
    let here = RoomKey {
        map: mon.map,
        room: mon.room,
    };
    let here_changed = world.room_state.get_mut(&here).is_some_and(|s| {
        let mut changed = false;
        for m in &mut s.monsters {
            if *m == n {
                *m = ActiveMonsterId(0);
                changed = true;
            }
        }
        changed
    });
    if here_changed {
        save_room(world, here);
    }
    if let Some(k) = world.monsters.get_mut(&mon.knownnum)
        && k.curalive > 0
    {
        k.curalive -= 1;
        if settime {
            k.killed_at = world.wall;
        }
        save_known_monster(world, mon.knownnum);
    }
    delete_active_record(world, n);
}

/// The end of [`remove_active_monster`] and `check_kill_monster`: the record is deleted
/// and its number goes to the head of the free list (65535, `NOACTNUM`, has no record and
/// is not freed).
pub fn delete_active_record(world: &mut World, n: ActiveMonsterId) {
    if n == NOACTNUM {
        return;
    }
    // the number is read into the cache, then its slot is freed (T-086)
    let exists = world.active_monsters.slot_of(n).is_some();
    world.active_monsters.cache_mut().delete(n.0 as u32, exists);
    if let Some(slot) = world.active_monsters.slot_of(n) {
        world.active_monsters.remove(slot);
    }
    world.active_monsters.saved.remove(&n);
    world.active_monsters.marked.get_mut().remove(&n);
    world.active_monsters.quiet.get_mut().remove(&n);
    // a write still to come would bring the record back
    world
        .active_monsters
        .evictions
        .get_mut()
        .retain(|e| match e {
            Eviction::Written(m) => m.number != n,
            Eviction::Kept(k) => *k != n,
        });
    persist(world, PersistRequest::ActiveMonsterDelete(n));
    world.active_monsters.numbers.give_back(n);
}

/// The monsters in play brought up to date with their known monsters' edits, at a content
/// reload (`World::reload_content`). A monster copies its known monster's name, level,
/// armour, experience, hit points and the rest when it is made ([`super::generate`]), and
/// shows and fights from that copy from then on, so a monster already in play (a
/// shopkeeper who never dies, say) would keep its old name and numbers until it died and
/// came back.
///
/// For each known monster whose record changed between `old` and the world's monsters now,
/// each of its monsters in play takes the members the edit changed, and only those: what
/// play changed in the others stays. A name one of the known monster's random names gave it
/// is kept (only a monster with the old known name is renamed). Hit points and energy follow
/// a changed maximum: one at its maximum goes to the new one, one below it stays, at most the
/// new maximum. Each monster changed is written. Daydream's publishing makes the same change
/// to the rows it writes (`daydream_store::actives`). Returns how many changed.
pub fn refresh_from_known(
    world: &mut World,
    old: &BTreeMap<MonsterNo, silvermere_types::records::KnownMonster>,
) -> usize {
    let edited: BTreeMap<MonsterNo, (&silvermere_types::records::KnownMonster, _)> = old
        .iter()
        .filter_map(|(n, was)| {
            let now = world.monsters.get(n)?;
            (now != was).then(|| (*n, (was, now.clone())))
        })
        .collect();
    if edited.is_empty() {
        return 0;
    }
    let mut changed = Vec::new();
    for m in world.active_monsters.values_mut() {
        let Some((was, now)) = edited.get(&m.knownnum) else {
            continue;
        };
        let before = m.clone();
        refresh_one(m, was, now);
        if *m != before {
            changed.push(m.number);
        }
    }
    for &n in &changed {
        save_active_monster(world, n);
    }
    changed.len()
}

/// One monster in play, from its known monster as it `was` and is `now`.
fn refresh_one(
    m: &mut ActiveMonster,
    was: &silvermere_types::records::KnownMonster,
    now: &silvermere_types::records::KnownMonster,
) {
    macro_rules! follow {
        ($($a:ident <- $k:ident),* $(,)?) => {
            $(if was.$k != now.$k {
                m.$a = now.$k.clone();
            })*
        };
    }
    follow!(
        level <- level,
        exp <- exp,
        ac <- ac,
        dr <- dr,
        alignment <- alignment,
        followpct <- followpct,
        montype <- montype,
        grouprole <- grouprole,
        hpregen <- hpregen,
        weapon <- weapon,
        wornitem <- wornitem,
    );
    // the name, unless the monster has one of its random names
    if was.name != now.name && m.name == was.name {
        m.name = now.name.clone();
    }
    // a maximum, and the current value that follows it
    if was.maxhp != now.maxhp {
        let new_max = now.maxhp;
        m.hp = if m.hp >= m.maxhp {
            new_max
        } else {
            m.hp.min(new_max)
        };
        m.maxhp = new_max;
    }
    if was.energy != now.energy {
        let new_max = now.energy as i16;
        let full = i32::from(m.energy) >= i32::from(m.maxenergy);
        m.energy = if full {
            now.energy
        } else {
            m.energy.min(now.energy)
        };
        m.maxenergy = new_max;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T-113: the last save of each row stays where it was, everything else in order;
    /// nothing before `from` is touched.
    #[test]
    fn coalescing_keeps_the_last_save_of_each_row() {
        let known = |n: i32, curalive: u16| {
            EngineOutput::Persist(PersistRequest::MonsterState {
                number: MonsterNo(n),
                curalive,
                killed_at: 0,
            })
        };
        let active = |item: i32, active: u16| {
            EngineOutput::Persist(PersistRequest::ItemActive {
                item: silvermere_types::ids::ItemNo(item),
                active,
            })
        };
        let gone = EngineOutput::Persist(PersistRequest::ActiveMonsterDelete(ActiveMonsterId(5)));
        let mut outbox = vec![
            known(1, 9),
            known(1, 1),
            active(1, 1),
            known(2, 2),
            gone,
            known(1, 3),
            active(1, 2),
            EngineOutput::Persist(PersistRequest::ActiveMonsterDelete(ActiveMonsterId(5))),
        ];
        coalesce_saves(&mut outbox, 1);
        let got: Vec<String> = outbox.iter().map(|o| format!("{o:?}")).collect();
        let want: Vec<String> = [
            known(1, 9),
            known(2, 2),
            EngineOutput::Persist(PersistRequest::ActiveMonsterDelete(ActiveMonsterId(5))),
            known(1, 3),
            active(1, 2),
            EngineOutput::Persist(PersistRequest::ActiveMonsterDelete(ActiveMonsterId(5))),
        ]
        .iter()
        .map(|o| format!("{o:?}"))
        .collect();
        assert_eq!(got, want);
    }

    /// Freed numbers come back oldest first.
    #[test]
    fn numbers_are_reused_oldest_first() {
        let mut f = FreeList::default();
        assert_eq!(f.take(), ActiveMonsterId(1));
        assert_eq!(f.take(), ActiveMonsterId(2));
        assert_eq!(f.take(), ActiveMonsterId(3));
        f.give_back(ActiveMonsterId(2));
        f.give_back(ActiveMonsterId(1));
        assert_eq!(f.take(), ActiveMonsterId(2));
        assert_eq!(f.take(), ActiveMonsterId(1));
        assert_eq!(f.take(), ActiveMonsterId(4));
    }

    /// The gaps below the highest number, lowest reused first.
    #[test]
    fn build_lists_the_gaps() {
        let used = [ActiveMonsterId(2), ActiveMonsterId(5)];
        let mut f = FreeList::build(used.iter());
        assert_eq!(
            f.waiting().collect::<Vec<_>>(),
            vec![ActiveMonsterId(4), ActiveMonsterId(3), ActiveMonsterId(1)]
        );
        assert_eq!(f.take(), ActiveMonsterId(1));
        assert_eq!(f.take(), ActiveMonsterId(3));
        assert_eq!(f.take(), ActiveMonsterId(4));
        assert_eq!(f.take(), ActiveMonsterId(6));
    }

    /// An MBBSEmu run of the original (2026-12-24): with active numbers 1-39999 and
    /// 65534, two new monsters were numbered 65535 then 65536. Silvermere's documented
    /// normalization skips 65535 (docs/differences.md).
    #[test]
    fn an_allocation_above_65534_skips_the_sentinel() {
        let mut f = FreeList {
            last: 65534,
            ..Default::default()
        };
        assert_eq!(f.take(), ActiveMonsterId(65536));
        assert_eq!(f.take(), ActiveMonsterId(65537));
    }

    /// An MBBSEmu run of the original (2026-12-24): with active numbers 1-39999 and
    /// 45000, a new monster was numbered 45001, not 40000. The startup free list stops
    /// below MAXACTMONS while `last` still tracks the real highest active number.
    #[test]
    fn build_stops_the_gaps_at_maxactmons() {
        let used = [ActiveMonsterId(45_000)];
        let mut f = FreeList::build(used.iter());
        assert_eq!(f.last, 45_000);
        let waiting: Vec<ActiveMonsterId> = f.waiting().collect();
        assert_eq!(waiting.len(), 39_999);
        assert_eq!(waiting.first(), Some(&ActiveMonsterId(39_999)));
        assert_eq!(waiting.last(), Some(&ActiveMonsterId(1)));
        assert_eq!(f.take(), ActiveMonsterId(1));
    }

    /// The first allocation after a load reads the highest active number then, not the
    /// one loaded (the MBBSEmu run above: 1-39999 and 45000 active, a new monster 45001).
    #[test]
    fn first_allocation_reads_the_highest_active_number_lazily() {
        let mk = |n| crate::world::blank::clear_active_monster(ActiveMonsterId(n));
        let mut a = ActiveMonsters::load(&[mk(1), mk(2), mk(3), mk(4), mk(5)]);
        let slot = a.slot_of(ActiveMonsterId(5)).unwrap();
        a.remove(slot);
        assert_eq!(a.take_number(), ActiveMonsterId(5));
        assert!(a.by_number(ActiveMonsterId(65535)).is_none());
    }

    /// A freed high number reused after the highest active number went down does not make
    /// the next new number repeat an active one.
    #[test]
    fn reusing_a_freed_high_number_does_not_repeat_it() {
        let mk = |n| crate::world::blank::clear_active_monster(ActiveMonsterId(n));
        let mut a = ActiveMonsters::load(&[mk(1), mk(2), mk(3)]);
        let slot = a.slot_of(ActiveMonsterId(3)).unwrap();
        a.remove(slot);
        a.numbers.give_back(ActiveMonsterId(3));
        assert_eq!(a.take_number(), ActiveMonsterId(3));
        assert_eq!(a.take_number(), ActiveMonsterId(4));
    }

    /// Silvermere's documented normalization (docs/differences.md): a new active monster
    /// skips 65535; the original allocated 65535 then 65536 in the MBBSEmu run above.
    #[test]
    fn active_number_skips_the_sentinel() {
        let mut a = ActiveMonsters {
            numbers: FreeList {
                last: 65534,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(a.take_number(), ActiveMonsterId(65536));
    }

    /// Silvermere's documented normalization (docs/differences.md): loading or looking up
    /// 65535 never yields a live record.
    #[test]
    fn the_sentinel_is_not_a_live_record() {
        let sentinel = crate::world::blank::clear_active_monster(NOACTNUM);
        let a = ActiveMonsters::load(&[sentinel]);
        assert!(a.peek(NOACTNUM).is_none());
        let mut a = ActiveMonsters::default();
        a.insert(crate::world::blank::clear_active_monster(NOACTNUM));
        let hits = a.cache().hits();
        let last = a.cache().last_used_slot();
        assert!(a.by_number(NOACTNUM).is_none());
        assert!(a.by_number_mut(NOACTNUM).is_none());
        assert_eq!(a.touch(NOACTNUM), super::super::cache::Lookup::Missing);
        assert_eq!(a.cache().hits(), hits);
        assert_eq!(a.cache().last_used_slot(), last);
    }
}
