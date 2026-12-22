//! Materials that can be used by name.
//!
//! The values follow measured data where it exists: metals from the OpenPBR
//! paper (appendix D), indices of refraction from physicallybased.info.

use super::{Material, Texture, Vec3};

/// Every built-in name with a short description, for `strok guide` and hints.
pub const NAMES: &[(&str, &str)] = &[
    ("paint", "smooth satin paint in the color of `fill`"),
    ("paper", "matte paper or card"),
    ("plastic", "hard shiny plastic"),
    ("rubber", "dull rubber or silicone"),
    ("ceramic", "glazed ceramic"),
    ("lacquer", "color under deep varnish, like a car or a piano"),
    ("gold", "polished gold"),
    ("silver", "polished silver"),
    ("copper", "polished copper"),
    ("brass", "polished brass"),
    ("steel", "satin steel"),
    ("brushed-steel", "steel with fine parallel scratches"),
    ("aluminium", "blasted aluminium, like a laptop"),
    ("iron", "rough dark iron"),
    ("chrome", "a mirror"),
    ("hammered-copper", "copper beaten by hand"),
    ("glass", "clear glass"),
    ("frosted-glass", "glass that blurs what is behind it"),
    ("water", "still water"),
    ("rippled-water", "water with small waves"),
    ("diamond", "a cut gem"),
    ("ice", "slightly cloudy ice"),
    ("wax", "candle wax that light sinks into"),
    ("skin", "skin that light sinks into"),
    ("milk", "white and soft, like milk or thick plastic"),
    ("marble", "white marble with gray veins"),
    ("dark-marble", "black marble with light veins"),
    ("concrete", "cast concrete"),
    ("plaster", "an uneven white wall"),
    ("terrazzo", "polished stone chips"),
    ("oak", "light wood"),
    ("walnut", "dark wood"),
    ("planks", "a floor of oak boards"),
    ("tiles", "glazed square tiles"),
    ("linen", "coarse woven cloth"),
    ("velvet", "cloth that lights up along its edges"),
    ("leather", "grained leather"),
    ("snow", "fresh snow"),
];

fn hex(rgb: u32) -> Vec3 {
    let channel = |shift: u32| {
        let c = f64::from((rgb >> shift) & 0xff) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [channel(16), channel(8), channel(0)]
}

/// Look up a built-in material.
pub fn named(name: &str) -> Option<Material> {
    let base = Material::default();
    let metal = |color: Vec3, roughness: f64| Material {
        color,
        metal: 1.0,
        roughness,
        wear: 0.25,
        ..base
    };
    Some(match name {
        "paint" => Material {
            roughness: 0.42,
            wear: 0.15,
            ..base
        },
        "paper" => Material {
            color: hex(0xf4f1ea),
            roughness: 0.95,
            bend: 1.3,
            ..base
        },
        "plastic" => Material {
            roughness: 0.22,
            bend: 1.49,
            wear: 0.15,
            ..base
        },
        "rubber" => Material {
            color: hex(0x2a2a2c),
            roughness: 0.75,
            wear: 0.2,
            ..base
        },
        "ceramic" => Material {
            color: hex(0xeeeae2),
            roughness: 0.6,
            coat: 1.0,
            wear: 0.1,
            ..base
        },
        "lacquer" => Material {
            color: hex(0x8c1018),
            roughness: 0.45,
            coat: 1.0,
            ..base
        },
        "gold" => metal([1.0, 0.773, 0.307], 0.16),
        "silver" => metal([0.991, 0.985, 0.974], 0.14),
        "copper" => metal([0.932, 0.623, 0.522], 0.2),
        "brass" => metal([0.962, 0.713, 0.464], 0.22),
        "steel" => metal([0.56, 0.56, 0.55], 0.32),
        "chrome" => Material {
            wear: 0.0,
            ..metal([0.654, 0.685, 0.701], 0.03)
        },
        "aluminium" => metal([0.916, 0.923, 0.924], 0.42),
        "iron" => Material {
            texture: Texture::Concrete,
            scale: 0.1,
            bump: 0.3,
            accent: hex(0x5a5048),
            wear: 0.6,
            ..metal([0.42, 0.40, 0.38], 0.55)
        },
        "brushed-steel" => Material {
            texture: Texture::Brushed,
            scale: 0.1,
            bump: 0.5,
            accent: [0.5, 0.5, 0.49],
            ..metal([0.58, 0.58, 0.57], 0.28)
        },
        "hammered-copper" => Material {
            texture: Texture::Hammered,
            scale: 0.04,
            bump: 0.8,
            accent: [0.86, 0.52, 0.42],
            ..metal([0.932, 0.623, 0.522], 0.2)
        },
        "glass" => Material {
            color: [1.0; 3],
            clear: 1.0,
            bend: 1.52,
            roughness: 0.0,
            ..base
        },
        "frosted-glass" => Material {
            color: [1.0; 3],
            clear: 1.0,
            bend: 1.52,
            roughness: 0.35,
            ..base
        },
        "water" => Material {
            color: hex(0xeaf6f8),
            clear: 1.0,
            bend: 1.333,
            roughness: 0.0,
            ..base
        },
        "rippled-water" => Material {
            color: hex(0xd8eef2),
            clear: 1.0,
            bend: 1.333,
            roughness: 0.0,
            texture: Texture::Ripples,
            scale: 0.3,
            bump: 0.5,
            ..base
        },
        "diamond" => Material {
            color: [1.0; 3],
            clear: 1.0,
            bend: 2.417,
            roughness: 0.0,
            ..base
        },
        "ice" => Material {
            color: hex(0xe4f3f8),
            clear: 1.0,
            bend: 1.31,
            roughness: 0.12,
            texture: Texture::Plaster,
            scale: 0.15,
            bump: 0.3,
            ..base
        },
        "wax" => Material {
            color: hex(0xf6e3bd),
            roughness: 0.45,
            soft: 0.05,
            wear: 0.2,
            ..base
        },
        "skin" => Material {
            color: hex(0xd9a183),
            roughness: 0.48,
            bend: 1.4,
            soft: 0.012,
            texture: Texture::Leather,
            scale: 0.01,
            bump: 0.15,
            accent: hex(0xd09678),
            wear: 0.3,
            ..base
        },
        "milk" => Material {
            color: hex(0xfaf6ee),
            roughness: 0.3,
            bend: 1.35,
            soft: 0.05,
            ..base
        },
        "marble" => Material {
            color: hex(0xefece6),
            accent: hex(0x7c7f86),
            roughness: 0.14,
            soft: 0.008,
            texture: Texture::Marble,
            scale: 0.5,
            wear: 0.15,
            ..base
        },
        "dark-marble" => Material {
            color: hex(0x16171a),
            accent: hex(0xcfc8ba),
            roughness: 0.12,
            texture: Texture::Marble,
            scale: 0.5,
            wear: 0.15,
            ..base
        },
        "concrete" => Material {
            color: hex(0xa9a6a0),
            accent: hex(0x86837d),
            roughness: 0.85,
            texture: Texture::Concrete,
            scale: 0.5,
            bump: 0.4,
            wear: 0.3,
            ..base
        },
        "plaster" => Material {
            color: hex(0xeeebe4),
            accent: hex(0xe2ded6),
            roughness: 0.92,
            texture: Texture::Plaster,
            scale: 0.25,
            bump: 0.35,
            ..base
        },
        "terrazzo" => Material {
            color: hex(0xe6e1d8),
            accent: hex(0xa4583c),
            roughness: 0.22,
            texture: Texture::Terrazzo,
            scale: 0.05,
            wear: 0.3,
            ..base
        },
        "oak" => Material {
            color: hex(0xc79a63),
            accent: hex(0x9a6c3b),
            roughness: 0.48,
            texture: Texture::Wood,
            scale: 0.08,
            bump: 0.25,
            wear: 0.3,
            ..base
        },
        "walnut" => Material {
            color: hex(0x7a5236),
            accent: hex(0x3f2718),
            roughness: 0.42,
            texture: Texture::Wood,
            scale: 0.08,
            bump: 0.25,
            wear: 0.3,
            ..base
        },
        "planks" => Material {
            color: hex(0xc39a66),
            accent: hex(0x94683b),
            roughness: 0.45,
            texture: Texture::Planks,
            scale: 0.14,
            bump: 0.4,
            wear: 0.45,
            ..base
        },
        "tiles" => Material {
            color: hex(0xe9ecea),
            accent: hex(0x8f8d87),
            roughness: 0.12,
            texture: Texture::Tiles,
            scale: 0.15,
            bump: 0.6,
            wear: 0.25,
            ..base
        },
        "linen" => Material {
            color: hex(0xd8ccb4),
            accent: hex(0xb7a788),
            roughness: 0.95,
            fuzz: 0.25,
            texture: Texture::Weave,
            scale: 0.004,
            bump: 0.8,
            ..base
        },
        "velvet" => Material {
            color: hex(0x5a1022),
            accent: hex(0x4a0a1a),
            roughness: 0.95,
            fuzz: 1.0,
            texture: Texture::Plaster,
            scale: 0.06,
            bump: 0.15,
            ..base
        },
        "leather" => Material {
            color: hex(0x6b3f24),
            accent: hex(0x4b2a17),
            roughness: 0.5,
            texture: Texture::Leather,
            scale: 0.012,
            bump: 0.6,
            wear: 0.4,
            ..base
        },
        "snow" => Material {
            color: hex(0xf3f7fb),
            accent: hex(0xe9f0f8),
            roughness: 0.8,
            soft: 0.03,
            texture: Texture::Plaster,
            scale: 0.08,
            bump: 0.5,
            ..base
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_name_is_a_material_with_sane_values() {
        for (name, _) in NAMES {
            let m = named(name).unwrap_or_else(|| panic!("{name} is listed but missing"));
            for c in m.color.iter().chain(&m.accent) {
                assert!((0.0..=1.0).contains(c), "{name}: color {c}");
            }
            for v in [m.metal, m.roughness, m.clear, m.coat, m.fuzz, m.wear] {
                assert!((0.0..=1.0).contains(&v), "{name}: {v}");
            }
            assert!(m.scale > 0.0, "{name}");
        }
        assert!(named("unobtainium").is_none());
    }
}
