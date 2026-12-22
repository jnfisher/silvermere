//! The room-number walk shared by the start-up room pass and the daily cleanup.
//!
//! Each map is tried from room 1 upward, recording every present room and a miss for every
//! missing number. The walk of a map ends once at least [`MAXMISSROOMS`] numbers have been
//! missing and the current number is past the map's highest present room: a dense map
//! therefore runs through its rooms and then 50 misses, while a sparse map continues to its
//! last present room even when more than 50 numbers before it were missing. The scan ends
//! after [`MAXMISSMAPS`] maps have been counted empty; a map whose first number is missing
//! is counted once at that miss even if it has a later room.

use crate::world::World;
use silvermere_types::ids::RoomKey;

/// Missing room numbers a map's scan reaches before it can end.
pub const MAXMISSROOMS: u32 = 50;
/// Empty maps that end the scan.
pub const MAXMISSMAPS: u32 = 100;

/// The highest present room number on `map`, looking only at that map's key range.
fn highest_room(world: &World, map: u32) -> Option<u32> {
    world
        .rooms
        .range(RoomKey::new(map, 0)..=RoomKey::new(map, u32::MAX))
        .next_back()
        .map(|(key, _)| key.room.0)
}

/// The key of room number `room` on `map`, when the number fits a room id.
fn room_key(map: u32, room: u64) -> Option<RoomKey> {
    u32::try_from(room).ok().map(|room| RoomKey::new(map, room))
}

/// Every room number the walk tries, in order: the room, or `None` for a missing one.
pub fn tries(world: &World) -> Vec<Option<RoomKey>> {
    let mut out = Vec::new();
    let mut missing_maps = 0u32;
    let mut map = 1u32;
    while missing_maps < MAXMISSMAPS {
        let highest = highest_room(world, map);
        let mut missing_rooms = 0u32;
        let mut room_found = false;
        let mut map_missed = false;
        let mut room = 1u64;
        loop {
            let key = room_key(map, room);
            if let Some(key) = key
                && world.rooms.contains_key(&key)
            {
                room_found = true;
                out.push(Some(key));
            } else {
                out.push(None);
                missing_rooms += 1;
                // The first miss of a map with no room yet counts it empty, even when the
                // map has a present room further on.
                if !room_found && !map_missed {
                    missing_maps += 1;
                    map_missed = true;
                }
            }
            let past_highest = highest.is_none_or(|highest| room > u64::from(highest));
            if missing_rooms >= MAXMISSROOMS && past_highest {
                break;
            }
            room += 1;
        }
        map += 1;
    }
    out
}

/// The present rooms [`tries`] finds, in order.
pub fn rooms(world: &World) -> Vec<RoomKey> {
    tries(world).into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{World, WorldSnapshot, blank};
    use silvermere_types::config::GameConfig;
    use silvermere_types::ids::RoomKey;

    fn world_with(rooms: impl IntoIterator<Item = RoomKey>) -> World {
        let mut rooms: Vec<RoomKey> = rooms.into_iter().collect();
        if !rooms.contains(&RoomKey::new(1, 1)) {
            rooms.push(RoomKey::new(1, 1));
        }
        let mut snapshot = WorldSnapshot::default();
        for key in &rooms {
            snapshot.rooms.push(blank::clear_room(*key));
        }
        // The special rooms have to exist on map 1; pick one the fixture has.
        let config = GameConfig {
            start_room: 1,
            reinc_room: 1,
            evil_reinc_room: 1,
            jail_room: 1,
            ..GameConfig::default()
        };
        World::load(config, 8, snapshot, 0).expect("world loads")
    }

    // the stock `.vir` import: every shipped map's room numbers are dense 1..=N, so decoding
    // the room walk has each map try its rooms and then 50 missing numbers
    #[test]
    fn dense_map_sequence_is_the_legacy_prefix() {
        let world = world_with((1..=10).map(|room| RoomKey::new(1, room)));
        let tries = tries(&world);
        let mut want: Vec<Option<RoomKey>> =
            (1..=10).map(|room| Some(RoomKey::new(1, room))).collect();
        want.extend(std::iter::repeat_n(None, MAXMISSROOMS as usize));
        assert_eq!(&tries[..want.len()], want.as_slice());
        assert_eq!(
            tries.len(),
            10 + (MAXMISSMAPS as usize + 1) * MAXMISSROOMS as usize,
            "the map's own 50 misses then 50 for each empty map up to the scan limit"
        );
    }

    #[test]
    fn highest_room_is_bounded_to_its_map() {
        let world = world_with([
            RoomKey::new(1, 2),
            RoomKey::new(2, 100),
            RoomKey::new(2, 200),
        ]);
        assert_eq!(highest_room(&world, 1), Some(2));
        assert_eq!(highest_room(&world, 2), Some(200));
        assert_eq!(highest_room(&world, 3), None);
    }

    #[test]
    fn room_numbers_beyond_a_room_id_are_never_keys() {
        assert_eq!(
            room_key(1, u64::from(u32::MAX)),
            Some(RoomKey::new(1, u32::MAX))
        );
        assert_eq!(room_key(1, u64::from(u32::MAX) + 1), None);
    }
}
