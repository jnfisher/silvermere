//! The schema's records back into the flat records: what a mod pack is written over.
//!
//! A mod pack is applied to the world in the database, not to a set of data files, so the
//! record each row updates is rebuilt from the schema's record ([`crate::nmr::modpack`]).
//! Each function here is the inverse of the decoder's `to_*` / `split_*`: every member the
//! schema carries is set, and the members it does not (`unk_*`, cache bytes, `modified`)
//! are zero, as no column of NMR's import writes them back either. The decoders' tests
//! check `to_x(&from_x(&to_x(r))) == to_x(r)` for every record of the stock world.

use silvermere_types::records::{
    Action, Class, Item, KnownMonster, Message, Race, Room, Shop, Spell,
};

use super::super::decode::{
    ActionRecord, ClassRecord, ItemRecord, MonsterRecord, MudmsgRecord, RaceRecord, Raw,
    RoomRecord, ShopRecord, SpellRecord, Text,
};

fn text<const N: usize>(s: &str) -> Text<N> {
    Text(s.to_string())
}

fn texts<const N: usize, const M: usize>(s: &[String; M]) -> [Text<N>; M] {
    std::array::from_fn(|i| text(&s[i]))
}

fn abilities<const N: usize>(
    slots: &[silvermere_types::records::AbilitySlot; N],
) -> ([i16; N], [i16; N]) {
    (
        std::array::from_fn(|i| slots[i].0.code() as i16),
        std::array::from_fn(|i| slots[i].1),
    )
}

/// [`crate::decode::to_item`] backwards.
pub fn from_item(x: &Item) -> ItemRecord {
    let (abilities, abilvals) = abilities(&x.abilities);
    ItemRecord {
        number: x.number.0,
        level: x.level,
        limit: x.limit,
        unk_0x008: Raw::default(),
        name: text(&x.name),
        desc: texts(&x.desc),
        hiddesc: texts(&x.hiddesc),
        active: x.active,
        weight: x.weight,
        type_: x.item_type.code() as i16,
        abilities,
        charges: x.charges,
        energy: x.energy,
        cost: x.cost,
        classes: x.classes.map(|c| c.0 as i16),
        unk_0x338: 0,
        unk_0x33a: 0,
        unk_0x33c: 0,
        mindmg: x.mindmg,
        maxdmg: x.maxdmg,
        ac: x.ac,
        races: x.races.map(|r| i32::from(r.0)),
        negates: x.negates.map(|s| i32::from(s.0)),
        wpntype: x.wpntype.code() as i16,
        armtype: x.armtype.code() as i16,
        worn: x.worn.code() as u8,
        accuracy: x.accuracy,
        dr: x.dr,
        gettable: x.gettable,
        strreq: x.strreq,
        unk_0x3a1: 0,
        unk_0x3a5: 0,
        unk_0x3a9: 0,
        cash: x.cash.to_runic_first().map(|c| c as i32),
        unk_0x3bf: Raw::default(),
        unk_0x3d7: 0,
        speed: x.speed,
        dirty: 0,
        abilvals,
        hitmsg: x.hitmsg.0,
        missmsg: x.missmsg.0,
        textnum: x.textnum.0,
        destroymsg: x.destroymsg.0,
        unk_0x414: 0,
        unk_0x418: 0,
        unk_0x41c: 0,
        nodrop: x.nodrop,
        currency: x.currency.code() as u8,
        retain: x.retain,
        robable: x.robable,
        destroy: x.destroy,
    }
}

/// [`crate::decode::to_spell`] backwards.
pub fn from_spell(x: &Spell) -> SpellRecord {
    let (abilities, abilvals) = abilities(&x.abilities);
    SpellRecord {
        number: x.number.0,
        name: text(&x.name),
        descs: texts(&x.descs),
        resist: x.resist,
        unk_0x08A: Raw::default(),
        levelcap: x.levelcap,
        flags: x.flags.bits(),
        unk_0x0A2: Raw::default(),
        abilvals,
        energy: x.energy,
        level: x.level,
        minval: x.minval,
        maxval: x.maxval,
        type_: x.spell_type.code() as i16,
        resmode: x.resmode.code() as u8,
        diff: x.diff,
        durlvl: x.durlvl,
        target: x.target.code() as i16,
        duration: x.duration,
        element: x.element.code() as i16,
        unk_0x0CE: Raw::default(),
        resstat: x.resstat.code() as u8,
        magery: x.magery.code() as i16,
        abilities,
        msgnum: x.msgnum.0,
        mana: x.mana,
        maxinc: x.maxinc,
        maxlvls: x.maxlvls,
        magelvl: x.magelvl,
        mininc: x.mininc,
        minlvls: x.minlvls,
        durinc: x.durinc,
        durlvls: x.durlvls,
        shortnm: text(&x.shortnm),
        modified: 0,
        unk_0x0FC: 0,
    }
}

/// [`crate::decode::to_class`] backwards.
pub fn from_class(x: &Class) -> ClassRecord {
    let (abilities, abilvals) = abilities(&x.abilities);
    ClassRecord {
        number: x.number.0,
        name: text(&x.name),
        basehp: x.basehp,
        hplevel: x.hplevel,
        exp: x.exp,
        attmult: x.attmult,
        maxenergy: x.maxenergy,
        restored: x.restored,
        abilities,
        magery: x.magery.code() as i16,
        magelvl: x.magelvl,
        weapon: x.weapon.code() as i16,
        armour: x.armour.code() as i16,
        combat: x.combat,
        abilvals,
        unk_0x05E: Raw::default(),
        titles: x.titles.0,
        modified: 0,
        unk_0x069: Raw::default(),
    }
}

/// [`crate::decode::to_race`] backwards.
pub fn from_race(x: &Race) -> RaceRecord {
    let (abilities, abilvals) = abilities(&x.abilities);
    RaceRecord {
        number: x.number.0,
        name: text(&x.name),
        minint: x.minint,
        minwil: x.minwil,
        minstr: x.minstr,
        minhea: x.minhea,
        minagi: x.minagi,
        mincha: x.mincha,
        hpbonus: x.hpbonus,
        maxenergy: x.maxenergy,
        restored: x.restored,
        abilities,
        basecp: x.basecp,
        abilvals,
        unk_0x05C: Raw::default(),
        exp: x.exp,
        modified: 0,
        unk_0x065: 0,
        maxint: x.maxint,
        maxwil: x.maxwil,
        maxstr: x.maxstr,
        maxhea: x.maxhea,
        maxagi: x.maxagi,
        maxcha: x.maxcha,
        unk_0x072: Raw::default(),
    }
}

/// [`crate::decode::to_message`] backwards.
pub fn from_message(x: &Message) -> MudmsgRecord {
    MudmsgRecord {
        number: x.number.0,
        msgs: texts(&x.msgs),
        modified: 0,
        unk_0x0FB: Raw::default(),
    }
}

/// [`crate::decode::to_action`] backwards.
pub fn from_action(x: &Action) -> ActionRecord {
    ActionRecord {
        name: text(&x.name),
        texts: texts(&x.texts),
        targets: x.targets.bits() as i16,
        unk_0x390: Raw::default(),
    }
}

/// [`crate::decode::split_shop`] backwards (the stock is the shop's own `qty`).
pub fn from_shop(x: &Shop) -> ShopRecord {
    ShopRecord {
        number: x.number.0,
        name: text(&x.name),
        desc: texts(&x.desc),
        type_: x.shop_type.code() as i16,
        minlevel: x.minlevel,
        maxlevel: x.maxlevel,
        markup: x.markup,
        ownable: x.ownable,
        expandable: x.expandable,
        trainclass: x.trainclass.0,
        items: x.stock.map(|s| s.item.0),
        maxqty: x.stock.map(|s| s.maxqty),
        qty: x.stock.map(|s| s.qty),
        regentime: x.stock.map(|s| s.regentime),
        regennum: x.stock.map(|s| s.regennum),
        regenpct: x.stock.map(|s| s.regenpct),
        dirty: 0,
        unk_0x1dc: Raw::default(),
    }
}

/// [`crate::decode::split_room`] backwards.
pub fn from_room(x: &Room) -> RoomRecord {
    RoomRecord {
        mapnum: x.key.map.0,
        roomnum: x.key.room.0,
        unk_0x008: Raw::default(),
        name: text(&x.name),
        desc: texts(&x.desc),
        mapfile: text(&x.mapfile),
        exits: x.exits.map(|e| e.target.0),
        exittypes: x.exits.map(|e| e.kind.code() as i16),
        exitpar1s: x.exits.map(|e| e.par1),
        exitpar2s: x.exits.map(|e| e.par2),
        exitpar3s: x.exits.map(|e| e.par3),
        exitpar4s: x.exits.map(|e| e.par4),
        monsters: x.monsters.map(|m| m.0 as u32),
        type_: x.room_type.code() as i16,
        shopnum: x.shopnum.0,
        owner: text(&x.owner),
        minlevel: x.minlevel,
        maxlevel: x.maxlevel,
        genmonster: x.genmonster.0,
        light: x.light,
        ganghouse: x.ganghouse.code(),
        items: x.items.map(|i| i.item.0),
        itemuses: x.items.map(|i| i.uses),
        hiditems: x.hiditems.map(|i| i.item.0),
        hiduses: x.hiditems.map(|i| i.uses),
        runic: x.coins.runic,
        platinum: x.coins.platinum,
        gold: x.coins.gold,
        silver: x.coins.silver,
        copper: x.coins.copper,
        hidrunic: x.hidcoins.runic,
        hidplatinum: x.hidcoins.platinum,
        hidgold: x.hidcoins.gold,
        hidsilver: x.hidcoins.silver,
        hidcopper: x.hidcoins.copper,
        maxmonsters: x.maxmonsters,
        unk_0x555: 0,
        mongroup: x.mongroup,
        lastkill: x.lastkill,
        flags: x.flags.bits(),
        foundmask: x.foundmask,
        deathroom: x.deathroom.0,
        huproom: x.huproom.0,
        itemcounts: x.items.map(|i| i.count),
        hidcounts: x.hiditems.map(|i| i.count),
        cmdtext: x.cmdtext.0,
        unk_0x5AF: 0,
        regendelay: x.regendelay,
        areamax: x.areamax,
        areacount: x.areacount,
        ctlroom: x.ctlroom.0,
        specmon: x.specmon.0,
        placed: x.placed.map(|i| i.0),
        protmsg: x.protmsg.0,
        changed: 0,
        picktrap: x.picktrap,
        unk_0x5F0: 0,
        roomspell: x.roomspell,
        unk_0x5F5: 0,
        searchers: x.searchers,
        nummonsters: x.nummonsters,
    }
}

/// [`crate::decode::split_monster`] backwards, without the kill time (`killdate` and
/// `killtime` 0): it is live state, which the caller keeps from the monster it updates.
pub fn from_monster(x: &KnownMonster) -> MonsterRecord {
    let (abilities, abilvals) = abilities(&x.abilities);
    MonsterRecord {
        number: x.number.0,
        unk_0x004: Raw::default(),
        name: text(&x.name),
        montype: x.montype.code() as i16,
        level: x.level,
        genindex: x.genindex,
        wornitem: x.wornitem.0,
        weapon: x.weapon.0,
        dr: x.dr,
        ac: x.ac,
        group: x.group,
        followpct: x.followpct,
        magicres: x.magicres,
        bsdefense: x.bsdefense,
        exp: x.exp,
        maxhp: x.maxhp,
        energy: x.energy,
        hpregen: x.hpregen,
        abilities,
        abilvals,
        maxalive: x.maxalive,
        curalive: x.curalive,
        grouprole: x.grouprole.code() as i16,
        maxfollow: x.maxfollow,
        undead: x.undead,
        alignment: x.alignment.code() as i16,
        unk_0x0AB: 0,
        regenhrs: x.regenhrs,
        killdate: 0,
        killtime: 0,
        arrivemsg: x.arrivemsg.0,
        deathmsg: x.deathmsg.0,
        items: x.items.map(|i| i.item.0),
        itemuses: x.items.map(|i| i.uses),
        itempcts: x.items.map(|i| i.pct),
        cash: x.cash.to_runic_first(),
        talktext: x.talktext.0,
        charmlvl: x.charmlvl,
        namelist: x.namelist,
        atktypes: x.attacks.map(|a| a.kind.code() as u8),
        atkaccs: x.attacks.map(|a| a.accuracy),
        atkpcts: x.attacks.map(|a| a.pct),
        atkmins: x.attacks.map(|a| a.min),
        atkmaxs: x.attacks.map(|a| a.max),
        hitmsgs: x.attacks.map(|a| a.hitmsg.0),
        defmsgs: x.attacks.map(|a| a.defmsg.0),
        missmsgs: x.attacks.map(|a| a.missmsg.0),
        atkenergies: x.attacks.map(|a| a.energy),
        randtext: x.randtext.0,
        charmres: x.charmres,
        unk_0x192: 0,
        hitspells: x.attacks.map(|a| a.hitspell.0),
        deathspell: x.deathspell.0,
        unk_0x19F: 0,
        unk_0x1A1: 0,
        unk_0x1A3: 0,
        unk_0x1A4: 0,
        dirty: 0,
        createspell: x.createspell.0,
        spells: x.spells.map(|s| s.spell.0),
        spellpcts: x.spells.map(|s| s.pct),
        spelllvls: x.spells.map(|s| s.level),
        desc: texts(&x.desc),
        gender: x.gender.code() as u8,
    }
}
