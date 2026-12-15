//! Definitions: records scripts add to the world or change in it.

use silvermere_script::define::{Definitions, StockNames, Target, WorldRecords, install};
use silvermere_script::{IdLock, Kind, load_sources};
use silvermere_types::enums::{
    Ability, ArmourType, Currency, Element, ItemType, Magery, ResistMode, ResistStat, ShopType,
    SpellTarget, SpellType, WeaponClass, WeaponType, WornLocation,
};
use silvermere_types::flags::SpellFlags;
use silvermere_types::ids::{ClassNo, ItemNo, MessageNo, RaceNo, ShopNo, SpellNo, TextBlockNo};
use silvermere_types::records::{Class, Coins, Item, Message, Shop, ShopSlot, Spell, TextBlock};

use crate::support::{rng, vm};

fn item(n: i32, name: &str) -> Item {
    Item {
        number: ItemNo(n),
        level: 0,
        limit: 0,
        name: name.into(),
        desc: Default::default(),
        hiddesc: Default::default(),
        active: 0,
        weight: 40,
        item_type: ItemType::Weapon,
        abilities: [(Ability::None, 0); silvermere_types::NITEMABILS],
        charges: 0,
        energy: 0,
        cost: 10,
        classes: [ClassNo(0); 10],
        mindmg: 1,
        maxdmg: 5,
        ac: 0,
        races: [RaceNo(0); 10],
        negates: [SpellNo(0); 10],
        wpntype: WeaponType::ALL[0],
        armtype: ArmourType::ALL[0],
        worn: WornLocation::Nowhere,
        accuracy: 0,
        dr: 0,
        gettable: 1,
        strreq: 0,
        cash: Coins::default(),
        speed: 900,
        hitmsg: MessageNo(0),
        missmsg: MessageNo(0),
        textnum: TextBlockNo(0),
        destroymsg: MessageNo(0),
        nodrop: 0,
        currency: Currency::Copper,
        retain: 0,
        robable: 0,
        destroy: 0,
    }
}

fn shop(n: i32, name: &str, items: &[i32]) -> Shop {
    let mut stock = [ShopSlot {
        item: ItemNo(0),
        maxqty: 0,
        qty: 0,
        regentime: 0,
        regennum: 0,
        regenpct: 0,
    }; silvermere_types::NSHOPITEMS];
    for (slot, &i) in stock.iter_mut().zip(items) {
        slot.item = ItemNo(i);
        slot.maxqty = 5;
    }
    Shop {
        number: ShopNo(n),
        name: name.into(),
        desc: Default::default(),
        shop_type: ShopType::General,
        minlevel: 0,
        maxlevel: 0,
        markup: 100,
        ownable: 0,
        expandable: 0,
        trainclass: ClassNo(0),
        stock,
    }
}

fn warrior() -> Class {
    Class {
        number: ClassNo(1),
        name: "Warrior".into(),
        basehp: 6,
        hplevel: 4,
        exp: 0,
        attmult: 0,
        maxenergy: 0,
        restored: 0,
        abilities: [(Ability::None, 0); silvermere_types::NRECABILS],
        magery: Magery::None,
        magelvl: 0,
        weapon: WeaponClass::ALL[0],
        armour: ArmourType::ALL[0],
        combat: 6,
        titles: TextBlockNo(0),
    }
}

/// A self buff like the stock blur (129).
fn blur() -> Spell {
    let mut abilities = [(Ability::None, 0); 10];
    abilities[0] = (Ability::Dodge, 0);
    abilities[1] = (Ability::DescMsg, 68);
    Spell {
        number: SpellNo(129),
        name: "blur".into(),
        descs: ["This spell blurs the target.".into(), String::new()],
        resist: 1,
        levelcap: 0,
        flags: SpellFlags::empty(),
        abilities,
        energy: 0,
        level: 1,
        minval: 5,
        maxval: 5,
        spell_type: SpellType::from_code(3),
        resmode: ResistMode::from_code(1),
        diff: 10,
        durlvl: 0,
        target: SpellTarget::from_code(2),
        duration: 70,
        element: Element::from_code(4),
        resstat: ResistStat::from_code(0),
        magery: Magery::Mage,
        msgnum: MessageNo(7),
        mana: 4,
        maxinc: 0,
        maxlvls: 0,
        magelvl: 1,
        mininc: 0,
        minlvls: 0,
        durinc: 0,
        durlvls: 0,
        shortnm: "blur".into(),
    }
}

struct World {
    classes: Vec<Class>,
    items: Vec<Item>,
    shops: Vec<Shop>,
    spells: Vec<Spell>,
    texts: Vec<TextBlock>,
    messages: Vec<Message>,
}

fn world() -> World {
    World {
        classes: vec![warrior()],
        items: vec![
            item(68, "dagger"),
            item(87, "mace"),
            item(90, "club"),
            item(91, "club"),
        ],
        shops: vec![shop(5, "Sword Shop", &[68])],
        spells: vec![blur()],
        texts: vec![TextBlock {
            part: 0,
            number: TextBlockNo(9467),
            link: TextBlockNo(0),
            text: "10:giveitem 68\n".into(),
        }],
        messages: Vec::new(),
    }
}

fn stock_of(w: &World) -> StockNames {
    let mut s = StockNames::default();
    for c in &w.classes {
        s.add(Kind::Class, i64::from(c.number.0), &c.name);
    }
    for i in &w.items {
        s.add(Kind::Item, i64::from(i.number.0), &i.name);
    }
    for sh in &w.shops {
        s.add(Kind::Shop, i64::from(sh.number.0), &sh.name);
    }
    for sp in &w.spells {
        s.add(Kind::Spell, i64::from(sp.number.0), &sp.name);
    }
    for t in &w.texts {
        s.add(Kind::Text, i64::from(t.number.0), "");
    }
    s
}

/// Runs `script` against `w` and `lock`; the definitions and lock, or the errors.
fn define(w: &World, lock: IdLock, script: &str) -> Result<(Definitions, IdLock), String> {
    let vm = vm();
    let col = install(vm.lua(), lock, stock_of(w)).unwrap();
    load_sources(&vm, &[("t.lua".into(), script.into())], &mut rng()).map_err(|e| e.to_string())?;
    col.finish().map_err(|e| e.join("\n"))
}

fn apply(w: &mut World, d: &Definitions) -> Result<(), Vec<String>> {
    d.apply(WorldRecords {
        classes: &mut w.classes,
        items: &mut w.items,
        shops: &mut w.shops,
        spells: &mut w.spells,
        text_blocks: &mut w.texts,
        messages: &mut w.messages,
        rooms: &mut Vec::new(),
    })
}

const WAR_MAGE: &str = r#"
sm.define.class{
  id = "war_mage", number = 16, name = "War Mage",
  hp = "5-9", exp = 160, magic = "Mage-2", fighting = 3,
  weapons = "AnyOneHand", armour = "Chainmail",
  abilities = { { name = "Bash", value = 0 } },
  titles = { { from = 1, title = "Initiate" }, { from = 5, title = "Battlemage" } },
}
"#;

#[test]
fn a_new_class_is_built_from_the_help_terms() {
    let mut w = world();
    let (d, lock) = define(&w, IdLock::default(), WAR_MAGE).unwrap();
    assert_eq!(lock.get(Kind::Class, "war_mage"), Some(16));
    apply(&mut w, &d).unwrap();
    let c = w.classes.iter().find(|c| c.number == ClassNo(16)).unwrap();
    assert_eq!(c.name, "War Mage");
    assert_eq!((c.basehp, c.hplevel), (5, 4));
    assert_eq!(c.exp, 60);
    assert_eq!((c.magery, c.magelvl), (Magery::Mage, 2));
    assert_eq!(c.combat, 5);
    assert_eq!(c.abilities[0], (Ability::Bash, 0));
    // the titles block: one line per level, the last rank at or below it
    let block = w.texts.iter().find(|t| t.number == c.titles).unwrap();
    let lines: Vec<&str> = block.text.lines().collect();
    assert_eq!(lines.len(), 110);
    assert_eq!(lines[0], "Initiate");
    assert_eq!(lines[3], "Initiate");
    assert_eq!(lines[4], "Battlemage");
    assert_eq!(lines[109], "Battlemage");
    assert!(i64::from(c.titles.0) >= Kind::Text.range().0);
}

#[test]
fn a_new_class_needs_every_term() {
    let w = world();
    let e = define(
        &w,
        IdLock::default(),
        r#"sm.define.class{ id = "x", name = "X", hp = "5-9" }"#,
    )
    .unwrap_err();
    assert!(e.contains("a new class needs"), "{e}");
}

#[test]
fn a_stock_class_can_be_changed() {
    let mut w = world();
    let (d, _) = define(
        &w,
        IdLock::default(),
        r#"sm.define.class{ change = sm.stock.class("warrior"), exp = 130 }"#,
    )
    .unwrap();
    apply(&mut w, &d).unwrap();
    assert_eq!(w.classes[0].exp, 30);
    assert_eq!(w.classes[0].name, "Warrior");
}

#[test]
fn a_new_item_copies_its_template_and_overrides() {
    let mut w = world();
    let (d, lock) = define(
        &w,
        IdLock::default(),
        r#"
        sm.define.item{
          id = "throwing_dagger", like = sm.stock.item("dagger"),
          name = "throwing dagger", desc = { "A small balanced blade." },
          mindmg = 1, maxdmg = 5, speed = 800, strreq = 10, accuracy = 5, weight = 40,
          limit = 0, abilities = { { name = "BackstabMin", value = -15 } },
          tags = { "thrown" },
        }"#,
    )
    .unwrap();
    let n = lock.get(Kind::Item, "throwing_dagger").unwrap();
    assert_eq!(n, 9000);
    assert_eq!(
        d.tags.get(&(Kind::Item, n)).unwrap(),
        &vec!["thrown".to_string()]
    );
    apply(&mut w, &d).unwrap();
    let it = w.items.iter().find(|i| i64::from(i.number.0) == n).unwrap();
    assert_eq!(it.name, "throwing dagger");
    assert_eq!(it.desc[0], "A small balanced blade.");
    assert_eq!((it.speed, it.strreq, it.accuracy), (800, 10, 5));
    assert_eq!(it.cost, 10, "unnamed fields come from the template");
    assert_eq!(it.abilities[0], (Ability::BackstabMin, -15));
    // the template is untouched
    assert_eq!(w.items[0].name, "dagger");
}

#[test]
fn the_lock_keeps_numbers_across_runs_and_removed_names() {
    let w = world();
    let script = r#"
      sm.define.item{ id = "a", like = 68 }
      sm.define.item{ id = "b", like = 68 }"#;
    let (_, lock) = define(&w, IdLock::default(), script).unwrap();
    let text = lock.to_text();
    // a later run where `a` is gone and `c` is new: `b` keeps its number, `a`'s stays taken
    let lock2 = IdLock::parse(&text).unwrap();
    let (_, lock3) = define(
        &w,
        lock2,
        r#"
        sm.define.item{ id = "c", like = 68 }
        sm.define.item{ id = "b", like = 68 }"#,
    )
    .unwrap();
    assert_eq!(lock3.get(Kind::Item, "a"), Some(9000));
    assert_eq!(lock3.get(Kind::Item, "b"), Some(9001));
    assert_eq!(lock3.get(Kind::Item, "c"), Some(9002));
    assert!(lock3.changed());
}

#[test]
fn a_lock_entry_cannot_be_asked_for_another_number() {
    let w = world();
    let lock = IdLock::parse("class war_mage = 17\n").unwrap();
    let e = define(&w, lock, WAR_MAGE).unwrap_err();
    assert!(e.contains("asks for 16 but ids.lock gives it 17"), "{e}");
}

#[test]
fn a_number_the_world_uses_is_never_given_out() {
    let mut w = world();
    w.items.push(item(9000, "stock item in the fork range"));
    let (_, lock) = define(
        &w,
        IdLock::default(),
        r#"sm.define.item{ id = "x", like = 68 }"#,
    )
    .unwrap();
    assert_eq!(lock.get(Kind::Item, "x"), Some(9001));
}

#[test]
fn ids_are_order_free_through_sm_id() {
    let w = world();
    let (d, lock) = define(
        &w,
        IdLock::default(),
        r#"
        sm.define.shop{ id = "throwers", like = 5, name = "Throwers", items = { sm.id.item("knife") } }
        sm.define.item{ id = "knife", like = 68 }"#,
    )
    .unwrap();
    let knife = lock.get(Kind::Item, "knife").unwrap();
    assert_eq!(d.shops[0].items, vec![knife]);
}

#[test]
fn an_id_no_script_defines_is_an_error() {
    let w = world();
    let e = define(&w, IdLock::default(), r#"x = sm.id.item("ghost")"#).unwrap_err();
    assert!(e.contains("names a item no script defines"), "{e}");
}

#[test]
fn defining_a_name_twice_is_an_error() {
    let w = world();
    let e = define(
        &w,
        IdLock::default(),
        r#"sm.define.item{ id = "x", like = 68 } sm.define.item{ id = "x", like = 68 }"#,
    )
    .unwrap_err();
    assert!(e.contains("defined twice"), "{e}");
}

#[test]
fn stock_names_must_be_unique_and_present() {
    let w = world();
    let e = define(&w, IdLock::default(), r#"x = sm.stock.item("club")"#).unwrap_err();
    assert!(
        e.contains("2 stock items are called `club` (90, 91)"),
        "{e}"
    );
    let e = define(
        &w,
        IdLock::default(),
        r#"x = sm.stock.item("vorpal spoon")"#,
    )
    .unwrap_err();
    assert!(e.contains("no stock item is called `vorpal spoon`"), "{e}");
}

#[test]
fn stock_shops_get_items_added_and_new_shops_start_empty() {
    let mut w = world();
    let (d, lock) = define(
        &w,
        IdLock::default(),
        r#"
        sm.define.item{ id = "spike", like = 68 }
        sm.define.shop{ change = 5, items = { sm.id.item("spike") } }
        sm.define.shop{ id = "maces", like = 5, name = "Maces", items = { 87 } }"#,
    )
    .unwrap();
    apply(&mut w, &d).unwrap();
    let spike = lock.get(Kind::Item, "spike").unwrap();
    let sword = w.shops.iter().find(|s| s.number == ShopNo(5)).unwrap();
    let held: Vec<i64> = sword
        .stock
        .iter()
        .filter(|s| s.item.0 != 0)
        .map(|s| i64::from(s.item.0))
        .collect();
    assert_eq!(held, vec![68, spike]);
    let n = lock.get(Kind::Shop, "maces").unwrap();
    let maces = w.shops.iter().find(|s| i64::from(s.number.0) == n).unwrap();
    let held: Vec<i32> = maces
        .stock
        .iter()
        .filter(|s| s.item.0 != 0)
        .map(|s| s.item.0)
        .collect();
    assert_eq!(held, vec![87]);
    assert_eq!(maces.name, "Maces");
}

#[test]
fn a_stock_text_block_can_be_replaced() {
    let mut w = world();
    let (d, _) = define(
        &w,
        IdLock::default(),
        r#"sm.define.text{ replace = 9467, text = "lua loot.high_weapons\n" }"#,
    )
    .unwrap();
    apply(&mut w, &d).unwrap();
    let blocks: Vec<&TextBlock> = w
        .texts
        .iter()
        .filter(|t| t.number == TextBlockNo(9467))
        .collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].text, "lua loot.high_weapons\n");
}

#[test]
fn replacing_a_block_the_world_lacks_is_an_error() {
    let w = world();
    let e = define(
        &w,
        IdLock::default(),
        r#"sm.define.text{ replace = 1, text = "x" }"#,
    )
    .unwrap_err();
    assert!(e.contains("the world has no text block 1"), "{e}");
}

#[test]
fn long_text_is_split_into_parts_on_line_ends() {
    let mut w = world();
    let line = "x".repeat(900);
    let script = format!("sm.define.text{{ id = \"long\", text = string.rep(\"{line}\\n\", 5) }}");
    let (d, lock) = define(&w, IdLock::default(), &script).unwrap();
    apply(&mut w, &d).unwrap();
    let n = lock.get(Kind::Text, "long").unwrap();
    let parts: Vec<&TextBlock> = w
        .texts
        .iter()
        .filter(|t| i64::from(t.number.0) == n)
        .collect();
    assert_eq!(parts.len(), 3);
    assert!(
        parts
            .iter()
            .all(|p| p.text.len() <= 1999 && p.text.ends_with('\n'))
    );
}

#[test]
fn messages_and_help_are_collected() {
    let w = world();
    let (d, lock) = define(
        &w,
        IdLock::default(),
        r#"
        sm.define.message{ id = "spellstrike", texts = { "You strike!", "%s strikes!", "" } }
        sm.define.help{ words = "War Mages", text = "War Mages fight with steel and spell." }"#,
    )
    .unwrap();
    assert_eq!(lock.get(Kind::Message, "spellstrike"), Some(20_000));
    assert_eq!(d.messages[0].texts[1], "%s strikes!");
    assert!(matches!(d.messages[0].target, Target::New(20_000)));
    assert_eq!(d.help[0].words, "War Mages");
}

#[test]
fn unknown_names_are_reported() {
    let w = world();
    for (script, expect) in [
        (
            r#"sm.define.item{ id = "x", like = 68, abilities = { { name = "Flying" } } }"#,
            "unknown ability `Flying`",
        ),
        (
            r#"sm.define.item{ id = "x", like = 68, weapon_type = "Spoon" }"#,
            "unknown weapon type `Spoon`",
        ),
        (
            r#"sm.define.item{ id = "x", like = 4242 }"#,
            "like = 4242: no such item",
        ),
        (
            r#"sm.define.item{ id = "Bad Name", like = 68 }"#,
            "lower-case letters",
        ),
        (r#"sm.define.item{ like = 68 }"#, "give `id`"),
    ] {
        let e = define(&w, IdLock::default(), script).unwrap_err();
        assert!(e.contains(expect), "{script}: {e}");
    }
}

#[test]
fn the_lock_file_round_trips_and_rejects_bad_lines() {
    let text = "# a comment\nitem gavel = 9300\nclass war_mage = 16  # pinned\n";
    let lock = IdLock::parse(text).unwrap();
    assert_eq!(lock.get(Kind::Item, "gavel"), Some(9300));
    assert_eq!(IdLock::parse(&lock.to_text()).unwrap(), lock);
    for bad in [
        "item = 3",
        "thing x = 1",
        "item x = y",
        "item x = 1\nitem y = 1",
        "item x = 1\nitem x = 2",
    ] {
        assert!(IdLock::parse(bad).is_err(), "{bad}");
    }
}

// a script's run-time registrations are accepted and dropped while definitions are
// collected, so a file that defines records and registers hooks loads in both passes
#[test]
fn run_time_registrations_are_no_ops_while_defining() {
    let w = world();
    let (defs, _) = define(
        &w,
        IdLock::default(),
        "sm.on('login', function() end)
         sm.command{ word = 'wave', run = function() end }
         sm.clause('hello', function() end)
         sm.loot.table('chest', { { 1, item = 1 } })
         local fire = sm.event{ name = 'front_moved' }
         fire('the ford')
         assert(#sm.events() == 0 and sm.listening('login') == false)
         assert(sm.now() == 0 and sm.debug_write('x', 'y') == false)
         sm.define.help{ words = 'Waving', text = 'Wave.' }",
    )
    .expect("the file loads for definitions");
    assert_eq!(defs.help.len(), 1);
}

const FLAMETONGUE: &str = r#"
sm.define.message{ id = "ftng_end", texts = { "The flames on your weapon die away.", "", "Your weapon bursts into flame!" } }
sm.define.spell{
  id = "flametongue", like = sm.stock.spell("blur"), name = "flametongue", short = "ftng",
  desc = { "Wreathes your weapon in flame." },
  level = 3, mana = 6, duration = 60, magelvl = 2,
  abilities = { { name = "DescMsg", value = sm.id.message("ftng_end") } },
}
"#;

#[test]
fn a_new_spell_copies_its_template_and_overrides() {
    let mut w = world();
    let (d, lock) = define(&w, IdLock::default(), FLAMETONGUE).unwrap();
    let n = lock.get(Kind::Spell, "flametongue").unwrap();
    assert!((Kind::Spell.range().0..=Kind::Spell.range().1).contains(&n));
    let end = lock.get(Kind::Message, "ftng_end").unwrap();
    apply(&mut w, &d).unwrap();
    let s = w
        .spells
        .iter()
        .find(|s| i64::from(s.number.0) == n)
        .unwrap();
    assert_eq!(
        (s.name.as_str(), s.shortnm.as_str()),
        ("flametongue", "ftng")
    );
    assert_eq!((s.level, s.mana, s.duration, s.magelvl), (3, 6, 60, 2));
    assert_eq!(
        s.descs,
        ["Wreathes your weapon in flame.".to_string(), String::new()]
    );
    // the rest is blur's
    assert_eq!(s.spell_type, SpellType::from_code(3));
    assert_eq!(s.target, SpellTarget::from_code(2));
    assert_eq!(s.msgnum, MessageNo(7));
    // the list replaced blur's: the Dodge is gone
    assert_eq!(s.abilities[0], (Ability::DescMsg, end as i16));
    assert!(s.abilities[1..].iter().all(|a| a.0 == Ability::None));
    // blur itself is untouched
    assert_eq!(
        w.spells.iter().find(|s| s.number == SpellNo(129)).unwrap(),
        &blur()
    );
}

#[test]
fn a_stock_spell_can_be_changed_and_keeps_unlisted_abilities() {
    let mut w = world();
    let (d, _) = define(
        &w,
        IdLock::default(),
        "sm.define.spell{ change = 129, mana = 9 }",
    )
    .unwrap();
    apply(&mut w, &d).unwrap();
    let s = w.spells.iter().find(|s| s.number == SpellNo(129)).unwrap();
    assert_eq!(s.mana, 9);
    assert_eq!(s.abilities, blur().abilities);
    // an empty list clears them
    let (d, _) = define(
        &w,
        IdLock::default(),
        "sm.define.spell{ change = 129, abilities = {} }",
    )
    .unwrap();
    apply(&mut w, &d).unwrap();
    let s = w.spells.iter().find(|s| s.number == SpellNo(129)).unwrap();
    assert!(s.abilities.iter().all(|a| a.0 == Ability::None));
}

#[test]
fn bad_spells_are_refused() {
    let w = world();
    for (script, why) in [
        ("sm.define.spell{ id = 'x', name = 'x' }", "needs `like`"),
        (
            "sm.define.spell{ id = 'x', like = 5 }",
            "like = 5: no such spell",
        ),
        ("sm.define.spell{ change = 5 }", "the world has no spell 5"),
        (
            "sm.define.spell{ id = 'x', like = 129, short = 'toolong' }",
            "1-5 characters",
        ),
        (
            "sm.define.spell{ id = 'x', like = 129, mana = -1 }",
            "mana is 0 or more",
        ),
        (
            "sm.define.spell{ id = 'x', like = 129, magery = 'Wizard' }",
            "unknown magery",
        ),
    ] {
        let e = define(&w, IdLock::default(), script).unwrap_err();
        assert!(e.contains(why), "{script}: {e}");
    }
}

#[test]
fn an_items_price_can_be_in_another_currency() {
    let mut w = world();
    let (d, _) = define(
        &w,
        IdLock::default(),
        "sm.define.item{ id = 'scroll', like = 68, cost = 7, currency = 'Silver' }",
    )
    .unwrap();
    apply(&mut w, &d).unwrap();
    let it = w
        .items
        .iter()
        .find(|i| i.name == "dagger" && i.number.0 != 68)
        .unwrap();
    assert_eq!((it.cost, it.currency), (7, Currency::Silver));
    let e = define(
        &w,
        IdLock::default(),
        "sm.define.item{ id = 'scroll', like = 68, currency = 'Doubloons' }",
    )
    .unwrap_err();
    assert!(e.contains("unknown currency `Doubloons`"), "{e}");
}
