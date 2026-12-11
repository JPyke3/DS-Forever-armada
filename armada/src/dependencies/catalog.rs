use crate::launch::OptionalAddon;

#[derive(Debug)]
pub(crate) struct PackageOption {
    pub key: &'static str,
    pub title: &'static str,
    pub default: bool,
}

#[derive(Debug)]
pub(crate) struct Follow {
    pub repo: &'static str,
    pub tag_prefix: &'static str,
    pub asset_prefix: &'static str,
    pub asset_suffix: &'static str,
}

#[derive(Debug)]
pub(crate) struct Package {
    pub title: &'static str,
    pub version: &'static str,
    pub summary: &'static str,
    pub folders: &'static [&'static str],
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub repair: bool,
    pub preference: Option<OptionalAddon>,
    pub options: &'static [PackageOption],
    pub follow: Option<Follow>,
}

impl Package {
    pub(super) fn owner(&self) -> String {
        self.folders[0].to_ascii_lowercase()
    }
}

pub(crate) const PACKAGES: [&Package; 7] = [
    &POLESTAR,
    &SPOKEN,
    &MANNERS,
    &SPARKLES,
    &SMART_GRAPHICS,
    &LEVELSMITH,
    &QUESTTRAIL,
];
pub(crate) const SPOKEN_MODULES: [&Package; 4] = [
    &SPOKEN_QUESTS,
    &SPOKEN_PLACES,
    &SPOKEN_READABLES,
    &SPOKEN_BOSSES,
];

pub(crate) static QUESTIEDB: Package = Package {
    title: "QuestieDB",
    version: "1.1.10",
    summary: "",
    folders: &["QuestieDB"],
    url: "https://github.com/Questie/QuestieDB/releases/download/v1.1.10/QuestieDB-1.1.10-Forever.zip",
    size: 8_328_821,
    sha256: "b10b30cc5f93c74abaffc14cb1c2cd16f1201fc9232b02cb2d8421b9507e1ff4",
    repair: false,
    preference: None,
    options: &[],
    follow: None,
};

pub(crate) static POLESTAR: Package = Package {
    title: "Polestar",
    version: "0.4.4.2",
    summary: "Quest guide and walking routes.",
    folders: &[
        "Polestar",
        "Polestar_Nav",
        "Polestar_Arcade",
        "Polestar_Codex",
        "Polestar_FreeMode",
        "Polestar_Guides",
        "Polestar_Guides_Alliance",
        "Polestar_Guides_Horde",
        "Polestar_ItemDB",
        "Polestar_Nav_EK",
        "Polestar_Nav_Kalimdor",
        "Polestar_Options",
        "Polestar_QuestDB",
        "Polestar_Skins",
        "Polestar_deDE",
        "Polestar_esES",
        "Polestar_esMX",
        "Polestar_frFR",
        "Polestar_koKR",
        "Polestar_ptBR",
        "Polestar_ruRU",
        "Polestar_zhCN",
        "Polestar_zhTW",
    ],
    url: "https://github.com/fitzforge/polestar/releases/download/v0.4.4.2/Polestar-0.4.4.2.zip",
    size: 96_185_201,
    sha256: "def673c031fddb5f36ef5943f252b413b8376e4a2375759114ad10c421aab9ec",
    repair: true,
    preference: Some(OptionalAddon::Polestar),
    options: &[],
    follow: Some(Follow {
        repo: "fitzforge/polestar",
        tag_prefix: "v",
        asset_prefix: "Polestar-",
        asset_suffix: ".zip",
    }),
};

pub(crate) static SMART_GRAPHICS: Package = Package {
    title: "Smart Graphics",
    version: "1.1.0",
    summary: "Adjusts graphics to meet your target FPS. Enter /fsg in WoW to open its settings.",
    folders: &["ForeverSmartGraphics"],
    url: "https://github.com/racha/forever-smart-graphics/releases/download/v1.1.0/ForeverSmartGraphics-v1.1.0.zip",
    size: 220_654,
    sha256: "c92a8a374c94d78d7aec61e018351fe27a5bfc626b2bb37bbd55984c1a8d7d7e",
    repair: false,
    preference: Some(OptionalAddon::SmartGraphics),
    options: &[],
    follow: Some(Follow {
        repo: "racha/forever-smart-graphics",
        tag_prefix: "v",
        asset_prefix: "ForeverSmartGraphics-v",
        asset_suffix: ".zip",
    }),
};

pub(crate) static SPOKEN: Package = Package {
    title: "Spoken",
    version: "3.13.2",
    summary: "Reads quests, NPC dialogue, zone lore, and books aloud.",
    folders: &[
        "Spoken",
        "SpokenContributions",
        "Spoken_Bosses",
        "Spoken_Places",
        "Spoken_Quests",
        "Spoken_Readables",
    ],
    url: "https://github.com/rusty-key/spoken-wow/releases/download/spoken/v3.13.2/Spoken-3.13.2.zip",
    size: 72_638_495,
    sha256: "d3861be4c71648ed48de56e1bb62e127a3f140f4f7b275fa76c3182e398c4808",
    repair: false,
    preference: None,
    options: &SPOKEN_OPTIONS,
    follow: None,
};

pub(crate) static SPOKEN_OPTIONS: [PackageOption; 2] = [
    PackageOption {
        key: "stop_close",
        title: "Stop speech on B, Decline or close",
        default: true,
    },
    PackageOption {
        key: "stop_accept",
        title: "Stop speech on Accept",
        default: false,
    },
];

pub(crate) static SPOKEN_QUESTS: Package = Package {
    title: "Quests",
    version: "2.5.0",
    summary: "",
    folders: &[
        "SpokenQuestsAudioAlliance",
        "SpokenQuestsAudioGossip",
        "SpokenQuestsAudioHorde",
        "SpokenQuestsAudioShared",
    ],
    url: "https://github.com/rusty-key/spoken-wow/releases/download/quests-audio/v2.5.0/SpokenQuestsAudioAll-2.5.0.zip",
    size: 1_479_966_451,
    sha256: "bbe702b71f00f8c3586b6fd1c7d74ba67581449513b558627dfdc9787b0eb790",
    repair: false,
    preference: None,
    options: &[],
    follow: None,
};

pub(crate) static SPOKEN_PLACES: Package = Package {
    title: "Places",
    version: "2.1.0",
    summary: "",
    folders: &["SpokenPlacesAudio"],
    url: "https://github.com/rusty-key/spoken-wow/releases/download/places-audio/v2.1.0/SpokenPlacesAudio-2.1.0.zip",
    size: 456_216_109,
    sha256: "dc61d74619f40d7f91fa2ab8e547046a43dadac82d6095e07dd82ea335196e4b",
    repair: false,
    preference: None,
    options: &[],
    follow: None,
};

pub(crate) static SPOKEN_READABLES: Package = Package {
    title: "Readables",
    version: "2.3.0",
    summary: "",
    folders: &["SpokenReadablesAudio"],
    url: "https://github.com/rusty-key/spoken-wow/releases/download/readables-audio/v2.3.0/SpokenReadablesAudio-2.3.0.zip",
    size: 475_448_118,
    sha256: "7ef8d681a54b8b36c3096763795d45ec85f086df1135a70668f9fe7695bebbfa",
    repair: false,
    preference: None,
    options: &[],
    follow: None,
};

pub(crate) static SPOKEN_BOSSES: Package = Package {
    title: "Bosses",
    version: "1.0.0",
    summary: "",
    folders: &["SpokenBossesAudio"],
    url: "https://github.com/rusty-key/spoken-wow/releases/download/bosses-audio/v1.0.0/SpokenBossesAudio-1.0.0.zip",
    size: 157_070_901,
    sha256: "9d023d923bbf7894d0f92fec025ff99bbfb64cba42b86d1659874f422e1e71d6",
    repair: false,
    preference: None,
    options: &[],
    follow: None,
};

pub(crate) static MANNERS: Package = Package {
    title: "Manners",
    version: "1.15.25",
    summary: "Buffs other players and works with Smart Y.",
    folders: &[
        "Manners",
        "Manners_Achievements",
        "Manners_Combat",
        "Manners_MyBuffs",
        "Manners_Pets",
        "Manners_Services",
    ],
    url: "https://github.com/fpsacha/Manners/releases/download/v1.15.25/Manners-v1.15.25.zip",
    size: 20_661_874,
    sha256: "212bc5e01c5baa97f912b3a338b33bcdf034535d83caba4c4cab42ab4b3470a5",
    repair: false,
    preference: None,
    options: &[],
    follow: Some(Follow {
        repo: "fpsacha/Manners",
        tag_prefix: "v",
        asset_prefix: "Manners-v",
        asset_suffix: ".zip",
    }),
};

pub(crate) static SPARKLES: Package = Package {
    title: "Loot Sparkles",
    version: "2.2.0",
    summary: "Keeps quest item sparkles on. To turn them off after removal, enter /console outlineModeShowLootEffectWhenDisabled 0 in WoW.",
    folders: &["ForeverLootSparkles"],
    url: "https://github.com/svengabr/ForeverLootSparkles/releases/download/v2.2.0/ForeverLootSparkles-v2.2.0-forever.zip",
    size: 28_288,
    sha256: "b546e46b0bc1c70c6bfd506678f1ac7e82fe1be8814e0aeba9d06d7fac437aec",
    repair: false,
    preference: None,
    options: &[],
    follow: Some(Follow {
        repo: "svengabr/ForeverLootSparkles",
        tag_prefix: "v",
        asset_prefix: "ForeverLootSparkles-v",
        asset_suffix: "-forever.zip",
    }),
};

pub(crate) static LEVELSMITH: Package = Package {
    title: "LevelSmith",
    version: "1.13.0",
    summary: "Step-by-step profession leveling, 1 to 300, in the Professions room’s Guide tab.",
    folders: &["LevelSmith", "LevelSmith_DSForever"],
    url: "https://github.com/tsnider92/LevelSmith/releases/download/1.13.0/LevelSmith-DSForever-1.13.0.zip",
    size: 144_548,
    sha256: "aa8f5d9d1891ff42824314a9e50d5c06de364b0eefab50c5b159158d64b3968b",
    repair: false,
    preference: None,
    options: &[],
    follow: Some(Follow {
        repo: "tsnider92/LevelSmith",
        tag_prefix: "",
        asset_prefix: "LevelSmith-DSForever-",
        asset_suffix: ".zip",
    }),
};

pub(crate) static QUESTTRAIL: Package = Package {
    title: "QuestTrail",
    version: "3.2.1",
    summary: "Learns where quests are taken and handed in; an arrow that plans your route.",
    folders: &["QuestTrail"],
    url: "https://mediafilez.forgecdn.net/files/9234/965/QuestTrail-3.2.1.zip",
    size: 7_656_314,
    sha256: "3e1c72b7a159d2d895d8bee46c059d49c02fe0d54e3098b4abe5342fd98ad8b2",
    repair: false,
    preference: None,
    options: &[],
    follow: None,
};
