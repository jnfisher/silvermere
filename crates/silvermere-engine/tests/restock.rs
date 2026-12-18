//! Issue #80: every shop restocks, whatever its number, and every queued restock is visited,
//! however long the queue. The original's 200 shops and 1000 queue entries were the sizes of
//! its tables, not rules; silvermere walks the shops that exist and the whole queue. The tests
//! sit in `mod restock` so `cargo test -p silvermere-engine restock::` runs them.

mod restock {
    use std::sync::mpsc::Receiver;

    use crate::common::{
        TestClock, enter, install_text, special_rooms, test_config, tiny_snapshot,
    };
    use silvermere_engine::commands::sysop::{Key, Keys};
    use silvermere_engine::player_session::AccountRef;
    use silvermere_engine::shops::{self, RestockNode};
    use silvermere_engine::{Engine, EngineInput, EngineOutput, SeededRng, SessionId, World};
    use silvermere_rules::Rng;
    use silvermere_text::strip_ansi_str;
    use silvermere_types::enums::{MessageLevel, ShopType};
    use silvermere_types::ids::{AccountId, ClassNo, ItemNo, ShopNo};
    use silvermere_types::records::{Shop, ShopSlot};
    use silvermere_types::sizes::NSHOPITEMS;

    const GOODS: ItemNo = ItemNo(1);

    fn empty() -> ShopSlot {
        ShopSlot {
            item: ItemNo(0),
            maxqty: 0,
            qty: 0,
            regentime: 0,
            regennum: 0,
            regenpct: 0,
        }
    }

    /// A sold-out slot that always restocks (a 1-99 roll is always below 100).
    fn timed(regentime: u16) -> ShopSlot {
        ShopSlot {
            item: GOODS,
            maxqty: 5,
            qty: 0,
            regentime,
            regennum: 1,
            regenpct: 100,
        }
    }

    fn untimed() -> ShopSlot {
        ShopSlot {
            regentime: 0,
            ..timed(0)
        }
    }

    fn shop(number: i32, shop_type: ShopType, slots: &[ShopSlot]) -> Shop {
        let mut stock = [empty(); NSHOPITEMS];
        stock[..slots.len()].copy_from_slice(slots);
        Shop {
            number: ShopNo(number),
            name: format!("Store {number}"),
            desc: Default::default(),
            shop_type,
            minlevel: 0,
            maxlevel: 0,
            markup: 0,
            ownable: 0,
            expandable: 0,
            trainclass: ClassNo(0),
            stock,
        }
    }

    /// The tiny world with `shops` in its content, so the start-up pass sees them.
    fn world_with(shops: Vec<Shop>) -> World {
        install_text();
        let mut snap = tiny_snapshot();
        snap.shops = shops;
        World::load(test_config(), 8, snap, 0).expect("the restock world loads")
    }

    fn queued(w: &World, number: i32) -> Vec<RestockNode> {
        shops::pending_restocks(w, Some(ShopNo(number)))
    }

    fn qty(w: &World, number: i32) -> Vec<u16> {
        w.shops[&ShopNo(number)]
            .stock
            .iter()
            .filter(|s| s.item != ItemNo(0))
            .map(|s| s.qty)
            .collect()
    }

    /// Records every draw, answers the bottom of the range.
    struct Counting(Vec<(i32, i32)>);

    impl Rng for Counting {
        fn range(&mut self, lo: i32, hi: i32) -> i32 {
            self.0.push((lo, hi));
            lo
        }
        fn long(&mut self, lo: i64, _hi: i64) -> i64 {
            lo
        }
    }

    // The stock world numbers its shops 2-182; content can go past 199
    #[test]
    fn shops_past_199_are_queued_at_start_up() {
        let w = world_with(
            [2, 9, 41, 199, 200, 250, 1000]
                .into_iter()
                .map(|n| shop(n, ShopType::General, &[timed(10), untimed(), timed(30)]))
                .collect(),
        );
        for n in [2, 9, 41, 199, 200, 250, 1000] {
            assert_eq!(queued(&w, n).len(), 2, "shop {n}'s timed slots are queued");
            // the untimed slot got start-up's one roll
            assert_eq!(qty(&w, n)[1], 1, "shop {n}'s untimed slot is topped up");
        }
        assert_eq!(w.restock.len(), 14);
    }

    // Shops are initiated in number order, one draw per timed slot and one per untimed slot
    // below its ceiling: the stock world's order and draws are unchanged
    #[test]
    fn start_up_walks_the_shops_in_number_order() {
        let mut w = world_with(vec![]);
        for n in [250, 2, 200, 41] {
            let s = shop(n, ShopType::General, &[timed(10 + n as u16)]);
            w.shops.insert(s.number, s);
        }
        w.restock.clear();
        let mut rng = Counting(Vec::new());
        shops::initiate_all(&mut w, &mut rng);
        assert_eq!(rng.0, [(1, 12), (1, 51), (1, 210), (1, 260)]);
        let order: Vec<i32> = w.restock.iter().map(|n| n.shop.0).collect();
        assert_eq!(order, [2, 41, 200, 250]);
    }

    // Gang shops are still never initiated or restocked
    #[test]
    fn gang_shops_past_199_are_still_skipped() {
        let w = world_with(vec![shop(300, ShopType::GangShop, &[timed(10)])]);
        assert!(queued(&w, 300).is_empty());
    }

    // 60 shops of 20 timed slots: 1200 queued, every one due, every one topped up in one pass
    #[test]
    fn one_pass_visits_every_due_node_however_long_the_queue() {
        let slots = [timed(10); NSHOPITEMS];
        let mut w = world_with(
            (1..=60)
                .map(|n| shop(n, ShopType::General, &slots))
                .collect(),
        );
        assert_eq!(w.restock.len(), 1200);
        for n in &mut w.restock {
            n.due = 0;
        }
        w.restock_items();
        for n in 1..=60 {
            assert_eq!(qty(&w, n), [1; NSHOPITEMS], "shop {n} restocked");
        }
        // and again on the next pass, once they fall due
        for n in &mut w.restock {
            n.due = 0;
        }
        w.restock_items();
        assert_eq!(qty(&w, 1), [2; NSHOPITEMS]);
    }

    // A pass visits the queue from its head (the newest entry) back, one draw per due node
    // below its ceiling; a queue under 1000 draws what it drew before
    #[test]
    fn a_pass_draws_head_first() {
        let mut w = world_with(vec![
            shop(3, ShopType::General, &[timed(10), timed(10)]),
            shop(7, ShopType::General, &[timed(20)]),
        ]);
        for n in &mut w.restock {
            n.due = 0;
        }
        w.shops.get_mut(&ShopNo(3)).unwrap().stock[1].qty = 5;
        let mut rng = Counting(Vec::new());
        shops::restock_items(&mut w, &mut rng);
        // shop 7 slot 0, then shop 3 slot 1 (full: no draw), then shop 3 slot 0
        assert_eq!(rng.0, [(1, 100), (1, 100)]);
        assert_eq!(qty(&w, 7), [1]);
        assert_eq!(qty(&w, 3), [1, 5]);
    }

    // The daily cleanup's untimed roll reaches every shop
    #[test]
    fn the_cleanup_tops_up_shops_past_199() {
        let mut w = world_with(vec![]);
        let s = shop(450, ShopType::General, &[untimed(), timed(10)]);
        w.shops.insert(s.number, s);
        let mut rng = SeededRng::new(3);
        assert_eq!(shops::restock_untimed_all(&mut w, &mut rng), 1);
        assert_eq!(qty(&w, 450), [1, 0]);
    }

    // A content reload queues the new timed slots of every shop
    #[test]
    fn a_reload_queues_new_slots_of_shops_past_199() {
        let mut w = world_with(vec![]);
        let s = shop(321, ShopType::General, &[timed(10), untimed()]);
        w.shops.insert(s.number, s);
        let mut rng = SeededRng::new(3);
        assert_eq!(shops::queue_new_timed_slots(&mut w, &mut rng), 1);
        assert_eq!(queued(&w, 321).len(), 1);
    }

    struct Harness {
        engine: Engine<TestClock, SeededRng>,
        rx: Receiver<EngineOutput>,
        id: SessionId,
    }

    impl Harness {
        fn new(world: World) -> Self {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut engine = Engine::new(world, TestClock::new(), SeededRng::new(7), tx);
            let w = &mut engine.world;
            let id = enter(w, "Sysop", special_rooms()[0], MessageLevel::High);
            let s = w.session_mut(id).unwrap();
            s.flags.sysop = true;
            // the developer gate included: LIST RESTOCKING is a developer list
            s.sysop_keys = Key::ALL.iter().copied().collect::<Keys>();
            s.account = Some(AccountRef {
                id: AccountId(1),
                username: "SYSOP".into(),
                sysop: true,
                gameop: false,
                sex: b'M',
            });
            Self { engine, rx, id }
        }

        fn line(&mut self, text: &str) -> String {
            while self.rx.try_recv().is_ok() {}
            self.engine.handle(EngineInput::Line {
                id: self.id,
                text: text.into(),
            });
            let mut b = Vec::new();
            while let Ok(o) = self.rx.try_recv() {
                if let EngineOutput::Write { id, bytes } = o
                    && id == self.id
                {
                    b.extend(bytes);
                }
            }
            strip_ansi_str(&String::from_utf8_lossy(&b)).replace("\r\n", "\n")
        }
    }

    fn total(out: &str) -> Option<usize> {
        out.lines()
            .find_map(|l| l.trim().strip_prefix("Total I2R: "))
            .map(|n| n.trim().parse().unwrap())
    }

    fn listed(out: &str) -> usize {
        out.lines().filter(|l| l.starts_with("     [")).count()
    }

    // 120 shops of 20 timed slots: 2400 queued. The listing shows 2000 lines and counts all
    // 2400; a shop whose nodes are the oldest is listed in full.
    #[test]
    fn the_sysop_listing_counts_the_whole_queue() {
        let slots = [timed(10); NSHOPITEMS];
        let w = world_with(
            (1..=120)
                .map(|n| shop(n, ShopType::General, &slots))
                .collect(),
        );
        assert_eq!(w.restock.len(), 2400);
        let mut h = Harness::new(w);
        let all = h.line("sysop list restock");
        assert_eq!(listed(&all), 2000);
        assert_eq!(total(&all), Some(2400));
        // shop 1 was queued first: its nodes are the oldest
        let one = h.line("sysop list restock 1");
        assert!(one.contains("Stocking Info for shop 1:"), "{one}");
        assert_eq!(listed(&one), 20);
        assert_eq!(total(&one), Some(20));
    }
}
