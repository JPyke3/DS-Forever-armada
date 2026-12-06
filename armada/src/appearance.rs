use std::fmt::{self, Display};
use std::fs;
use std::io;
use std::path::Path;

use iced::{Color, Theme};
use serde_json::{Map, Value, json};

use crate::launch::{Settings, edit_profile};
use crate::skin::{self, Colors};

macro_rules! choices {
    ($name:ident { $first:ident => $default:literal $(, $choice:ident => $label:literal)* $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub(crate) enum $name {
            #[default]
            $first,
            $($choice,)*
        }

        impl $name {
            pub const ALL: &'static [Self] = &[Self::$first, $(Self::$choice,)*];

            fn label(self) -> &'static str {
                match self {
                    Self::$first => $default,
                    $(Self::$choice => $label,)*
                }
            }

            fn read(value: &Value) -> Self {
                Self::ALL.iter().copied()
                    .find(|candidate| value.as_str() == Some(candidate.label()))
                    .unwrap_or_default()
            }
        }

        impl Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.label())
            }
        }
    };
}

choices!(Accent {
    GameGold => "Game gold", PaleGold => "Pale gold", SilverWhite => "Silver white",
    Rose => "Rose", RoseGold => "Rose gold", Frost => "Frost", Jade => "Jade",
    Violet => "Violet", Ember => "Ember", Crimson => "Crimson",
});
choices!(Trim {
    Bronze => "Bronze", Gold => "Gold", Silver => "Silver", Rose => "Rose",
    RoseGold => "Rose gold", Frost => "Frost", Jade => "Jade", Violet => "Violet",
    Ember => "Ember", Steel => "Steel",
});
choices!(Tint {
    Warm => "Warm", Neutral => "Neutral", Cool => "Cool", Rose => "Rose",
    Moss => "Moss", Dusk => "Dusk",
});
choices!(Shade { Mid => "Mid", Deep => "Deep", Lift => "Lift" });
choices!(Text { Parchment => "Parchment", Paper => "Paper", Ice => "Ice", Blush => "Blush" });
choices!(Art { High => "High", Medium => "Medium", Low => "Low" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Preset {
    #[default]
    Classic,
    OledBronze,
    OledGold,
    OledSilver,
    OledRose,
    OledRoseGold,
    OledFrost,
    OledJade,
    DarkGold,
    DarkSilver,
    DarkRose,
    DarkViolet,
    Custom,
}

impl Preset {
    pub const ALL: &'static [Self] = &[
        Self::Classic,
        Self::OledBronze,
        Self::OledGold,
        Self::OledSilver,
        Self::OledRose,
        Self::OledRoseGold,
        Self::OledFrost,
        Self::OledJade,
        Self::DarkGold,
        Self::DarkSilver,
        Self::DarkRose,
        Self::DarkViolet,
        Self::Custom,
    ];

    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Classic => ("classic", "Classic Bronze"),
            Self::OledBronze => ("oled_bronze", "OLED Bronze"),
            Self::OledGold => ("oled_gold", "OLED Gold"),
            Self::OledSilver => ("oled_silver", "OLED Silver"),
            Self::OledRose => ("oled_rose", "OLED Rose"),
            Self::OledRoseGold => ("oled_rose_gold", "OLED Rose Gold"),
            Self::OledFrost => ("oled_frost", "OLED Frost"),
            Self::OledJade => ("oled_jade", "OLED Jade"),
            Self::DarkGold => ("dark_gold", "Dark Gold"),
            Self::DarkSilver => ("dark_silver", "Dark Silver"),
            Self::DarkRose => ("dark_rose", "Dark Rose"),
            Self::DarkViolet => ("dark_violet", "Dark Violet"),
            Self::Custom => ("custom", "Custom"),
        }
    }

    fn palette(self) -> Option<(Colors, f32)> {
        let (art_light, values) = match self {
            Self::Classic | Self::Custom => return None,
            Self::OledBronze => (
                0.30,
                [
                    0, 0, 0, 0x18120b, 0x33270f, 0xffd100, 0xc8aa6e, 0x4a3a1c, 0xe8dcc0, 0xb3a48a,
                    0xffd100, 0xffd100,
                ],
            ),
            Self::OledGold => (
                0.30,
                [
                    0, 0, 0, 0x17130a, 0x2f2507, 0xffe27a, 0xf2cc52, 0x6a5414, 0xdcd3be, 0xc4b690,
                    0xffe680, 0xffd100,
                ],
            ),
            Self::OledSilver => (
                0.30,
                [
                    0, 0, 0, 0x15171a, 0x2c3139, 0xf4f8ff, 0xb8bfc9, 0x3d424a, 0xcdd2d9, 0xa3a9b2,
                    0xf2f5fa, 0xffffff,
                ],
            ),
            Self::OledRose => (
                0.30,
                [
                    0, 0, 0, 0x1a1217, 0x3a1d2e, 0xff8cc6, 0xd9a3be, 0x55334a, 0xf0e6eb, 0xc4b5bd,
                    0xff8cc6, 0xffe3f1,
                ],
            ),
            Self::OledRoseGold => (
                0.30,
                [
                    0, 0, 0, 0x1a130f, 0x331f19, 0xf7b9a6, 0xdda48f, 0x563a30, 0xf2e4de, 0xc7b2a9,
                    0xffc2b0, 0xffe6dc,
                ],
            ),
            Self::OledFrost => (
                0.30,
                [
                    0, 0, 0, 0x12171c, 0x182632, 0x96d4ff, 0xa8cbe6, 0x33414e, 0xe4edf4, 0xafc0cd,
                    0xb8e4ff, 0xeef8ff,
                ],
            ),
            Self::OledJade => (
                0.30,
                [
                    0, 0, 0, 0x0e1812, 0x192c21, 0x7fe0a8, 0x9fd6b8, 0x2e4a3c, 0xe4edf4, 0xaeb8bc,
                    0x96e6b8, 0xe8f9ef,
                ],
            ),
            Self::DarkGold => (
                0.60,
                [
                    0x0b0a08, 0x0f0d0a, 0x12100c, 0x19160f, 0x2e2510, 0xffe27a, 0xf2cc52, 0x6a5414,
                    0xe6ddc6, 0xc2b48e, 0xffe680, 0xffd100,
                ],
            ),
            Self::DarkSilver => (
                0.70,
                [
                    0x0b0d10, 0x101113, 0x131417, 0x1a1c1f, 0x2b2f35, 0xffffff, 0xb8bfc9, 0x3d424a,
                    0xcdd2d9, 0xa3a9b2, 0xf2f5fa, 0xffffff,
                ],
            ),
            Self::DarkRose => (
                0.60,
                [
                    0x0f0b0d, 0x130e11, 0x171114, 0x1e161a, 0x3a2030, 0xff9ad0, 0xd9a3be, 0x55334a,
                    0xf0e4ea, 0xc6b3bd, 0xff9ad0, 0xffe3f1,
                ],
            ),
            Self::DarkViolet => (
                0.60,
                [
                    0x0b090e, 0x0f0b13, 0x120e18, 0x181320, 0x2a2136, 0xc7a0ff, 0xc2aee0, 0x3e3352,
                    0xf0f0f0, 0xbab9bc, 0xd1b1ff, 0xf5eeff,
                ],
            ),
        };
        let [
            ink,
            field,
            panel,
            raised,
            selected,
            accent,
            edge,
            edge_dim,
            text,
            muted,
            focus,
            action,
        ] = values.map(rgb);
        Some((
            Colors {
                ink,
                field,
                panel,
                raised,
                selected,
                accent,
                edge,
                edge_dim,
                text,
                muted,
                focus,
                action,
            },
            art_light,
        ))
    }
}

impl Display for Preset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.names().1)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Custom {
    pub accent: Accent,
    pub trim: Trim,
    pub tint: Tint,
    pub shade: Shade,
    pub text: Text,
    pub art: Art,
    pub oled: bool,
}

impl Custom {
    fn palette(self) -> (Colors, f32) {
        use Accent::*;
        let accent = rgb(match self.accent {
            GameGold => 0xffd100,
            PaleGold => 0xffe27a,
            SilverWhite => 0xf4f8ff,
            Rose => 0xff8cc6,
            RoseGold => 0xf7b9a6,
            Frost => 0x96d4ff,
            Jade => 0x7fe0a8,
            Violet => 0xc7a0ff,
            Ember => 0xff9a5c,
            Crimson => 0xff7070,
        });
        let (edge, edge_dim) = match self.trim {
            Trim::Bronze => (0xc8aa6e, 0x4a3a1c),
            Trim::Gold => (0xf2cc52, 0x6a5414),
            Trim::Silver => (0xb8bfc9, 0x3d424a),
            Trim::Rose => (0xd9a3be, 0x55334a),
            Trim::RoseGold => (0xdda48f, 0x563a30),
            Trim::Frost => (0xa8cbe6, 0x33414e),
            Trim::Jade => (0x9fd6b8, 0x2e4a3c),
            Trim::Violet => (0xc2aee0, 0x3e3352),
            Trim::Ember => (0xe0a07a, 0x553424),
            Trim::Steel => (0x9aa0a8, 0x34383e),
        };
        let (hue, saturation) = match self.tint {
            Tint::Warm => (32.0, 0.25),
            Tint::Neutral => (0.0, 0.0),
            Tint::Cool => (215.0, 0.25),
            Tint::Rose => (330.0, 0.25),
            Tint::Moss => (140.0, 0.25),
            Tint::Dusk => (265.0, 0.25),
        };
        let lightness = match self.shade {
            Shade::Deep => 0.03,
            Shade::Mid => 0.045,
            Shade::Lift => 0.07,
        };
        let ground = |add| {
            if self.oled {
                Color::BLACK
            } else {
                hsl(hue, saturation, lightness + add)
            }
        };
        let raised = hsl(
            hue,
            saturation,
            if self.oled { 0.075 } else { lightness + 0.055 },
        );
        let text = rgb(match self.text {
            Text::Parchment => 0xe8dcc0,
            Text::Paper => 0xf0f0f0,
            Text::Ice => 0xe4edf4,
            Text::Blush => 0xf0e6eb,
        });
        let art_light = match (self.art, self.oled) {
            (Art::High, false) => 0.80,
            (Art::Medium, false) => 0.60,
            (Art::Low, false) => 0.50,
            (Art::High, true) => 0.40,
            (Art::Medium, true) => 0.30,
            (Art::Low, true) => 0.22,
        };
        (
            Colors {
                ink: ground(0.0),
                field: ground(0.015),
                panel: ground(0.03),
                raised,
                selected: blend(raised, accent, 0.10),
                accent,
                edge: rgb(edge),
                edge_dim: rgb(edge_dim),
                text,
                muted: blend(text, raised, 0.25),
                focus: blend(accent, Color::WHITE, 0.18),
                action: if matches!(self.accent, GameGold | PaleGold) {
                    rgb(0xffd100)
                } else {
                    blend(accent, Color::WHITE, 0.82)
                },
            },
            art_light,
        )
    }
}

fn hsl(hue: f32, saturation: f32, lightness: f32) -> Color {
    let channel = |offset: f32| {
        let k = (offset + hue / 30.0_f32) % 12.0_f32;
        let amplitude = saturation * lightness.min(1.0 - lightness);
        quantize(lightness - amplitude * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0))
    };
    Color::from_rgb(channel(0.0), channel(8.0), channel(4.0))
}

fn blend(first: Color, second: Color, amount: f32) -> Color {
    let channel = |a, b| quantize(a * (1.0 - amount) + b * amount);
    Color::from_rgb(
        channel(first.r, second.r),
        channel(first.g, second.g),
        channel(first.b, second.b),
    )
}

fn quantize(channel: f32) -> f32 {
    (channel * 255.0).round_ties_even() / 255.0
}

fn rgb(value: u32) -> Color {
    Color::from_rgb8((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Choice {
    Preset(Preset),
    Accent(Accent),
    Trim(Trim),
    Tint(Tint),
    Shade(Shade),
    Text(Text),
    Art(Art),
    Oled(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Appearance {
    pub preset: Preset,
    pub custom: Custom,
}

impl Appearance {
    pub fn read() -> Self {
        Self::read_at(&Settings::config_dir().join("appearance.json"))
    }

    fn read_at(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(|data| Self::from_json(&data))
            .unwrap_or_default()
    }

    fn from_json(data: &Map<String, Value>) -> Self {
        let preset = Preset::ALL
            .iter()
            .copied()
            .find(|preset| data.get("theme").and_then(Value::as_str) == Some(preset.names().0))
            .unwrap_or_default();
        let custom = data.get("custom").unwrap_or(&Value::Null);
        Self {
            preset,
            custom: Custom {
                accent: Accent::read(&custom["accent"]),
                trim: Trim::read(&custom["metal"]),
                tint: Tint::read(&custom["tint"]),
                shade: Shade::read(&custom["shade"]),
                text: Text::read(&custom["text"]),
                art: Art::read(&custom["art"]),
                oled: custom["oled"].as_bool() == Some(true),
            },
        }
    }

    pub fn save(choice: Choice) -> io::Result<Self> {
        Self::save_at(&Settings::config_dir().join("appearance.json"), choice)
    }

    fn save_at(path: &Path, choice: Choice) -> io::Result<Self> {
        fs::create_dir_all(
            path.parent()
                .expect("appearance has a configuration directory"),
        )?;
        edit_profile(path, |data| {
            let preset = if let Choice::Preset(preset) = choice {
                preset
            } else {
                Preset::Custom
            };
            data.insert("theme".into(), json!(preset.names().0));
            let pick = match choice {
                Choice::Preset(_) => None,
                Choice::Accent(value) => Some(("accent", json!(value.label()))),
                Choice::Trim(value) => Some(("metal", json!(value.label()))),
                Choice::Tint(value) => Some(("tint", json!(value.label()))),
                Choice::Shade(value) => Some(("shade", json!(value.label()))),
                Choice::Text(value) => Some(("text", json!(value.label()))),
                Choice::Art(value) => Some(("art", json!(value.label()))),
                Choice::Oled(value) => Some(("oled", json!(value))),
            };
            if let Some((key, value)) = pick {
                let custom = data.entry("custom").or_insert_with(|| json!({}));
                if !custom.is_object() {
                    *custom = json!({});
                }
                custom[key] = value;
            }
            Ok(Self::from_json(data))
        })
    }

    pub fn presentation(self) -> Presentation {
        let palette = if self.preset == Preset::Custom {
            Some(self.custom.palette())
        } else {
            self.preset.palette()
        };
        let (theme, art_light) = match palette {
            Some((colors, art_light)) => (colors.theme(self.preset.names().1), art_light),
            None => (skin::classic_theme(), 1.0),
        };
        Presentation { theme, art_light }
    }
}

pub(crate) struct Presentation {
    pub theme: Theme,
    pub art_light: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_gtk_appearance_and_falls_back_per_field() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("appearance.json");
        fs::write(
            &path,
            br#"{"theme":"custom","custom":{"accent":"Violet","metal":"Steel","tint":"Dusk","shade":{},"text":"Ice","art":"Low","oled":true}}"#,
        )
        .unwrap();

        let appearance = Appearance::read_at(&path);
        assert_eq!(appearance.preset, Preset::Custom);
        assert_eq!(
            appearance.custom,
            Custom {
                accent: Accent::Violet,
                trim: Trim::Steel,
                tint: Tint::Dusk,
                text: Text::Ice,
                art: Art::Low,
                oled: true,
                ..Custom::default()
            },
        );
        let presentation = appearance.presentation();
        let colors = skin::colors(&presentation.theme);
        assert_eq!(colors.ink, Color::BLACK);
        assert_eq!(colors.accent, rgb(0xc7a0ff));
        assert_eq!(presentation.art_light, 0.22);
    }

    #[test]
    fn switches_presets_and_keeps_custom_values_and_other_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("appearance.json");
        fs::write(&path, br#"{"lighter":true,"home_map_full":false}"#).unwrap();
        assert_eq!(Appearance::read_at(&path).preset, Preset::Classic);

        Appearance::save_at(&path, Choice::Trim(Trim::Jade)).unwrap();
        Appearance::save_at(&path, Choice::Preset(Preset::OledRose)).unwrap();
        let preset = Appearance::read_at(&path);
        assert_eq!(preset.preset, Preset::OledRose);
        assert_eq!(
            skin::colors(&preset.presentation().theme).accent,
            rgb(0xff8cc6)
        );
        Appearance::save_at(&path, Choice::Preset(Preset::Custom)).unwrap();
        let custom = Appearance::read_at(&path);
        assert_eq!(custom.preset, Preset::Custom);
        assert_eq!(custom.custom.trim, Trim::Jade);
        let json: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(json["lighter"], true);
        assert_eq!(json["home_map_full"], false);
        assert_eq!(json["custom"]["metal"], "Jade");
    }
}
