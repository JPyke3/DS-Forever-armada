use crate::launch::OptionalAddon;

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
}

impl Package {
    pub(super) fn owner(&self) -> String {
        self.folders[0].to_ascii_lowercase()
    }
}

pub(crate) const PACKAGES: [&Package; 5] =
    [&POLESTAR, &SPOKEN, &MANNERS, &SPARKLES, &SMART_GRAPHICS];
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
};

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
};

pub(crate) static MANNERS: Package = Package {
    title: "Manners",
    version: "1.15.14",
    summary: "Buffs other players and works with Smart Y.",
    folders: &[
        "Manners",
        "Manners_Achievements",
        "Manners_Combat",
        "Manners_MyBuffs",
        "Manners_Pets",
        "Manners_Services",
    ],
    url: "https://github.com/fpsacha/Manners/releases/download/v1.15.14/Manners-v1.15.14.zip",
    size: 17_751_136,
    sha256: "3f00e62a7bb93a34088b4c7a4b0bf12117c8fd48c3cb0137a75fa842a3945889",
    repair: false,
    preference: None,
};

pub(crate) static SPARKLES: Package = Package {
    title: "Loot Sparkles",
    version: "2.1.0",
    summary: "Keeps quest item sparkles on. To turn them off after removal, enter /console outlineModeShowLootEffectWhenDisabled 0 in WoW.",
    folders: &["ForeverLootSparkles"],
    url: "https://github.com/svengabr/ForeverLootSparkles/releases/download/v2.1.0/ForeverLootSparkles-v2.1.0-forever.zip",
    size: 27_113,
    sha256: "84feef6c7096fce387880bad14c3ba8ede5b8882e4d90de076bd2287629d06af",
    repair: false,
    preference: None,
};
