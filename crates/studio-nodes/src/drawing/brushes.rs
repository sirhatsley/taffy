//! The brushes that come with the program. Each is only a list of settings of the
//! Brush tool, so every one of them can be a start for the user's own.
//!
//! `cargo run --release -p studio-render --example brushes brushes.png` draws all
//! of them.

use super::stroke::BRUSH;
use studio_api::node::Given::{self, Choice as C, Number as N, Switch as S};
use studio_api::node::ToolPreset;

const fn preset(group: &'static str, name: &'static str, hint: &'static str, values: &'static [(&'static str, Given)]) -> ToolPreset {
    ToolPreset { name, group, hint, tool: BRUSH, values }
}

const BASIC: &str = "Basic";
const INK: &str = "Ink";
const PENCIL: &str = "Pencil";
const DRY: &str = "Chalk and charcoal";
const PAINT: &str = "Paint";
const MARKER: &str = "Marker";
const LETTERS: &str = "Calligraphy";
const SPRAY: &str = "Airbrush and spray";
const TONE: &str = "Tone and texture";
const NATURE: &str = "Nature";
const DECOR: &str = "Decoration";

pub const PRESETS: &[ToolPreset] = &[
    preset(BASIC, "Round", "A plain round brush. The quickest to draw", &[]),
    preset(BASIC, "Even line", "One width, whatever the pressure", &[("size", N(5.0)), ("lightest", N(100.0))]),
    preset(BASIC, "Bold round", "For thick outlines", &[("size", N(22.0)), ("lightest", N(35.0))]),
    preset(BASIC, "Tapered", "Pointed at both ends, also with a mouse", &[("size", N(10.0)), ("lightest", N(45.0)), ("taperIn", N(30.0)), ("taperOut", N(45.0))]),
    preset(BASIC, "Soft round", "Fades out at the edge", &[("size", N(34.0)), ("lightest", N(30.0)), ("softness", N(75.0))]),
    preset(BASIC, "Square end", "One width with straight ends, for backgrounds and machines", &[("size", N(9.0)), ("lightest", N(100.0)), ("flat", S(true))]),

    preset(INK, "Studio pen", "Clean lines for animation, with a little life", &[("size", N(7.0)), ("lightest", N(35.0)), ("feel", N(15.0)), ("taperIn", N(4.0)), ("taperOut", N(8.0))]),
    preset(INK, "G-pen", "Springy, from hairlines to thick lines", &[("size", N(13.0)), ("lightest", N(4.0)), ("feel", N(35.0)), ("taperOut", N(12.0))]),
    preset(INK, "Mapping pen", "Very fine lines for details", &[("size", N(4.0)), ("lightest", N(10.0)), ("feel", N(20.0)), ("taperIn", N(8.0)), ("taperOut", N(15.0))]),
    preset(INK, "Brush pen", "Swells a lot, and gets thin when you are quick", &[("size", N(24.0)), ("lightest", N(3.0)), ("speed", N(-55.0)), ("taperIn", N(6.0)), ("taperOut", N(22.0))]),
    preset(INK, "Fineliner", "An even pen with a slightly uneven edge", &[("size", N(4.5)), ("lightest", N(85.0)), ("rough", N(14.0)), ("roughSize", N(70.0))]),
    preset(INK, "Rough ink", "Ink that runs into rough paper", &[("size", N(12.0)), ("lightest", N(18.0)), ("rough", N(62.0)), ("roughSize", N(38.0)), ("taperOut", N(10.0))]),
    preset(INK, "Dry ink", "A brush with little ink left", &[("size", N(20.0)), ("lightest", N(12.0)), ("rough", N(35.0)), ("roughSize", N(20.0)), ("bristles", N(13.0)), ("gaps", N(12.0)), ("dry", N(58.0)), ("taperOut", N(12.0))]),
    preset(INK, "Ballpoint", "Thin, and skips where you press lightly", &[("size", N(3.2)), ("lightest", N(65.0)), ("faintest", N(45.0)), ("grain", C("Paper")), ("grainSize", N(2.2)), ("grainDepth", N(42.0)), ("contrast", N(55.0))]),
    preset(INK, "Woodcut", "Hard and splintered", &[("size", N(18.0)), ("lightest", N(15.0)), ("rough", N(55.0)), ("roughSize", N(75.0)), ("grain", C("Streaks")), ("grainSize", N(3.0)), ("grainDepth", N(48.0)), ("contrast", N(100.0)), ("taperIn", N(10.0)), ("taperOut", N(25.0))]),

    preset(PENCIL, "Sketch pencil", "Pressure makes it darker", &[("size", N(5.0)), ("lightest", N(55.0)), ("faintest", N(20.0)), ("opacity", N(95.0)), ("grain", C("Paper")), ("grainSize", N(2.4)), ("grainDepth", N(44.0)), ("contrast", N(40.0))]),
    preset(PENCIL, "Soft pencil", "Dark and grainy, like a 6B", &[("size", N(10.0)), ("lightest", N(40.0)), ("faintest", N(28.0)), ("opacity", N(94.0)), ("grain", C("Paper")), ("grainSize", N(3.0)), ("grainDepth", N(60.0)), ("contrast", N(55.0))]),
    preset(PENCIL, "Hard pencil", "Thin and light, for construction lines", &[("size", N(2.6)), ("lightest", N(80.0)), ("faintest", N(18.0)), ("opacity", N(66.0)), ("grain", C("Paper")), ("grainSize", N(1.8)), ("grainDepth", N(38.0)), ("contrast", N(30.0))]),
    preset(PENCIL, "Side of the lead", "Wide and light, for shading", &[("size", N(42.0)), ("lightest", N(75.0)), ("faintest", N(15.0)), ("opacity", N(70.0)), ("roundness", N(45.0)), ("angle", N(-35.0)), ("softness", N(45.0)), ("grain", C("Paper")), ("grainSize", N(3.4)), ("grainDepth", N(78.0)), ("contrast", N(45.0))]),
    preset(PENCIL, "Animator's pencil", "A rough line that is alive when drawings change", &[("size", N(7.0)), ("lightest", N(30.0)), ("faintest", N(35.0)), ("rough", N(30.0)), ("roughSize", N(45.0)), ("grain", C("Chalk")), ("grainSize", N(3.6)), ("grainDepth", N(48.0)), ("contrast", N(70.0)), ("grainMoves", S(true))]),
    preset(PENCIL, "Colored pencil", "Waxy, and no two strokes have quite the same color", &[("size", N(8.0)), ("lightest", N(55.0)), ("faintest", N(25.0)), ("opacity", N(90.0)), ("grain", C("Paper")), ("grainSize", N(2.8)), ("grainDepth", N(58.0)), ("contrast", N(35.0)), ("hue", N(4.0)), ("light", N(25.0))]),

    preset(DRY, "Charcoal", "Coarse and dark", &[("size", N(26.0)), ("lightest", N(30.0)), ("faintest", N(30.0)), ("rough", N(45.0)), ("roughSize", N(22.0)), ("grain", C("Chalk")), ("grainSize", N(4.5)), ("grainDepth", N(82.0)), ("contrast", N(72.0))]),
    preset(DRY, "Vine charcoal", "Light and soft, to lay in shapes", &[("size", N(38.0)), ("lightest", N(60.0)), ("faintest", N(15.0)), ("opacity", N(80.0)), ("softness", N(40.0)), ("grain", C("Chalk")), ("grainSize", N(6.0)), ("grainDepth", N(72.0)), ("contrast", N(40.0))]),
    preset(DRY, "Chalk", "Catches on every bump of the board", &[("size", N(22.0)), ("lightest", N(70.0)), ("faintest", N(60.0)), ("rough", N(38.0)), ("roughSize", N(16.0)), ("grain", C("Chalk")), ("grainSize", N(3.2)), ("grainDepth", N(70.0)), ("contrast", N(95.0))]),
    preset(DRY, "Pastel", "Thick and powdery", &[("size", N(36.0)), ("lightest", N(65.0)), ("faintest", N(45.0)), ("rough", N(25.0)), ("roughSize", N(14.0)), ("grain", C("Paper")), ("grainSize", N(4.0)), ("grainDepth", N(62.0)), ("contrast", N(45.0)), ("light", N(20.0))]),
    preset(DRY, "Crayon", "Wax on paper, with bare spots", &[("size", N(16.0)), ("lightest", N(70.0)), ("rough", N(40.0)), ("roughSize", N(30.0)), ("grain", C("Paper")), ("grainSize", N(4.2)), ("grainDepth", N(72.0)), ("contrast", N(100.0))]),
    preset(DRY, "Conte stick", "A square stick that is held at an angle", &[("size", N(24.0)), ("lightest", N(55.0)), ("faintest", N(40.0)), ("roundness", N(30.0)), ("angle", N(-40.0)), ("grain", C("Canvas")), ("grainSize", N(2.8)), ("grainDepth", N(64.0)), ("contrast", N(75.0))]),

    preset(PAINT, "Bristle brush", "Shows its hairs, and runs dry", &[("size", N(40.0)), ("lightest", N(35.0)), ("bristles", N(24.0)), ("gaps", N(42.0)), ("dry", N(45.0)), ("rough", N(20.0)), ("roughSize", N(12.0))]),
    preset(PAINT, "Dry brush", "Almost no paint left", &[("size", N(46.0)), ("lightest", N(45.0)), ("bristles", N(38.0)), ("gaps", N(55.0)), ("dry", N(82.0)), ("rough", N(25.0)), ("roughSize", N(10.0))]),
    preset(PAINT, "Fan brush", "Few hairs that are far apart", &[("size", N(56.0)), ("lightest", N(60.0)), ("bristles", N(15.0)), ("gaps", N(82.0)), ("dry", N(35.0)), ("taperOut", N(15.0))]),
    preset(PAINT, "Gouache", "Flat and covering, with a dry edge", &[("size", N(34.0)), ("lightest", N(55.0)), ("roundness", N(55.0)), ("angle", N(-30.0)), ("rough", N(28.0)), ("roughSize", N(14.0)), ("grain", C("Streaks")), ("grainSize", N(3.2)), ("grainDepth", N(30.0)), ("contrast", N(70.0))]),
    preset(PAINT, "Oil flat", "A flat brush with streaks in the paint", &[("size", N(44.0)), ("lightest", N(65.0)), ("roundness", N(30.0)), ("angle", N(-55.0)), ("grain", C("Streaks")), ("grainSize", N(2.6)), ("grainDepth", N(42.0)), ("contrast", N(35.0)), ("light", N(20.0))]),
    preset(PAINT, "Watercolor", "Clear, with paint that gathers at the edge", &[("size", N(48.0)), ("lightest", N(30.0)), ("opacity", N(62.0)), ("wet", N(62.0)), ("rough", N(28.0)), ("roughSize", N(55.0)), ("grain", C("Marble")), ("grainSize", N(26.0)), ("grainDepth", N(22.0)), ("contrast", N(0.0))]),
    preset(PAINT, "Ink wash", "Softer than watercolor, and grainy", &[("size", N(54.0)), ("lightest", N(35.0)), ("faintest", N(35.0)), ("opacity", N(55.0)), ("softness", N(28.0)), ("wet", N(30.0)), ("grain", C("Paper")), ("grainSize", N(7.0)), ("grainDepth", N(42.0)), ("contrast", N(10.0))]),
    preset(PAINT, "Sponge", "Dabs of paint with holes", &[("size", N(46.0)), ("lightest", N(60.0)), ("tip", C("Cloud")), ("spacing", N(42.0)), ("scatter", N(16.0)), ("follow", S(false)), ("sizeJitter", N(35.0)), ("angleJitter", N(100.0)), ("grain", C("Paper")), ("grainSize", N(7.0)), ("grainDepth", N(80.0)), ("contrast", N(85.0))]),

    preset(MARKER, "Marker", "Even, clear and flat", &[("size", N(20.0)), ("lightest", N(90.0)), ("opacity", N(72.0)), ("roundness", N(60.0)), ("angle", N(-45.0))]),
    preset(MARKER, "Highlighter", "Wide, with straight ends. Lines show through", &[("size", N(30.0)), ("lightest", N(100.0)), ("opacity", N(38.0)), ("flat", S(true))]),
    preset(MARKER, "Felt tip", "A soft tip that streaks a little", &[("size", N(11.0)), ("lightest", N(60.0)), ("opacity", N(92.0)), ("rough", N(12.0)), ("roughSize", N(25.0)), ("grain", C("Streaks")), ("grainSize", N(1.6)), ("grainDepth", N(26.0)), ("contrast", N(20.0))]),
    preset(MARKER, "Old marker", "It should have been thrown away", &[("size", N(24.0)), ("lightest", N(75.0)), ("bristles", N(18.0)), ("gaps", N(8.0)), ("dry", N(66.0)), ("grain", C("Paper")), ("grainSize", N(2.6)), ("grainDepth", N(45.0)), ("contrast", N(70.0))]),

    preset(LETTERS, "Chisel pen", "A broad nib at 40 degrees", &[("size", N(24.0)), ("lightest", N(90.0)), ("roundness", N(12.0)), ("angle", N(-40.0))]),
    preset(LETTERS, "Italic pen", "A narrow, steep nib", &[("size", N(13.0)), ("lightest", N(75.0)), ("roundness", N(16.0)), ("angle", N(-52.0))]),
    preset(LETTERS, "Quill", "A split nib that opens under pressure", &[("size", N(17.0)), ("lightest", N(12.0)), ("feel", N(25.0)), ("roundness", N(35.0)), ("angle", N(-35.0)), ("rough", N(15.0)), ("roughSize", N(35.0)), ("taperOut", N(10.0))]),
    preset(LETTERS, "Sumi brush", "A big wet brush that dries on the way", &[("size", N(48.0)), ("lightest", N(4.0)), ("speed", N(-35.0)), ("bristles", N(22.0)), ("gaps", N(6.0)), ("dry", N(50.0)), ("rough", N(22.0)), ("roughSize", N(20.0)), ("taperOut", N(18.0))]),
    preset(LETTERS, "Scroll pen", "Two lines in one stroke", &[("size", N(20.0)), ("lightest", N(80.0)), ("bristles", N(2.0)), ("gaps", N(68.0)), ("dry", N(0.0))]),

    preset(SPRAY, "Airbrush", "Gets stronger where it passes again", &[("size", N(80.0)), ("lightest", N(100.0)), ("faintest", N(5.0)), ("tip", C("Dot")), ("softness", N(100.0)), ("spacing", N(12.0)), ("flow", N(16.0)), ("build", S(true))]),
    preset(SPRAY, "Glow", "One soft line that doesn't build up", &[("size", N(60.0)), ("lightest", N(50.0)), ("softness", N(100.0)), ("opacity", N(65.0))]),
    preset(SPRAY, "Spray can", "A dense cloud of drops", &[("size", N(9.0)), ("lightest", N(70.0)), ("tip", C("Dot")), ("spacing", N(48.0)), ("count", N(9.0)), ("scatter", N(420.0)), ("sizeJitter", N(88.0)), ("flowJitter", N(45.0))]),
    preset(SPRAY, "Fine spatter", "Specks from a toothbrush", &[("size", N(7.0)), ("lightest", N(60.0)), ("tip", C("Dot")), ("spacing", N(150.0)), ("count", N(3.0)), ("scatter", N(500.0)), ("sizeJitter", N(95.0))]),
    preset(SPRAY, "Ink splatter", "Blots of different sizes", &[("size", N(28.0)), ("lightest", N(35.0)), ("tip", C("Splat")), ("spacing", N(95.0)), ("count", N(2.0)), ("scatter", N(95.0)), ("sizeJitter", N(90.0)), ("angleJitter", N(100.0)), ("follow", S(false)), ("rough", N(25.0)), ("roughSize", N(45.0))]),

    preset(TONE, "Screentone", "Dots like in printed comics", &[("size", N(60.0)), ("lightest", N(85.0)), ("grain", C("Dots")), ("grainSize", N(7.0)), ("grainDepth", N(100.0)), ("contrast", N(100.0))]),
    preset(TONE, "Hatching", "Slanted lines all over the stroke", &[("size", N(60.0)), ("lightest", N(85.0)), ("grain", C("Lines")), ("grainSize", N(7.0)), ("grainDepth", N(100.0)), ("contrast", N(100.0))]),
    preset(TONE, "Crosshatching", "Lines in two directions", &[("size", N(60.0)), ("lightest", N(85.0)), ("grain", C("Crosshatch")), ("grainSize", N(9.0)), ("grainDepth", N(100.0)), ("contrast", N(100.0)), ("rough", N(12.0)), ("roughSize", N(20.0))]),
    preset(TONE, "Stipple", "Dots for shading. Press harder for larger ones", &[("size", N(5.0)), ("lightest", N(20.0)), ("tip", C("Dot")), ("spacing", N(190.0)), ("count", N(2.0)), ("scatter", N(260.0)), ("sizeJitter", N(35.0))]),
    preset(TONE, "Marble", "Veins of stone", &[("size", N(64.0)), ("lightest", N(80.0)), ("grain", C("Marble")), ("grainSize", N(14.0)), ("grainDepth", N(56.0)), ("contrast", N(60.0)), ("rough", N(18.0)), ("roughSize", N(16.0))]),
    preset(TONE, "Gravel", "Stones for the ground", &[("size", N(15.0)), ("lightest", N(60.0)), ("tip", C("Rock")), ("spacing", N(85.0)), ("count", N(2.0)), ("scatter", N(130.0)), ("sizeJitter", N(68.0)), ("angleJitter", N(100.0)), ("light", N(55.0))]),

    preset(NATURE, "Leaves", "Foliage on both sides of a branch", &[("size", N(26.0)), ("lightest", N(50.0)), ("tip", C("Leaf")), ("spacing", N(48.0)), ("count", N(2.0)), ("scatter", N(55.0)), ("sizeJitter", N(45.0)), ("angleJitter", N(48.0)), ("hue", N(8.0)), ("light", N(45.0))]),
    preset(NATURE, "Grass", "Draw to the right for blades that stand up", &[("size", N(46.0)), ("lightest", N(50.0)), ("tip", C("Grass")), ("angle", N(-88.0)), ("spacing", N(13.0)), ("scatter", N(10.0)), ("sizeJitter", N(55.0)), ("angleJitter", N(12.0)), ("light", N(45.0))]),
    preset(NATURE, "Fur", "Short hairs along the line", &[("size", N(24.0)), ("lightest", N(35.0)), ("tip", C("Grass")), ("roundness", N(55.0)), ("angle", N(-32.0)), ("spacing", N(9.0)), ("scatter", N(16.0)), ("sizeJitter", N(50.0)), ("angleJitter", N(9.0))]),
    preset(NATURE, "Clouds", "Puffs that make one shape", &[("size", N(56.0)), ("lightest", N(45.0)), ("tip", C("Cloud")), ("spacing", N(32.0)), ("scatter", N(26.0)), ("sizeJitter", N(55.0)), ("angleJitter", N(100.0))]),
    preset(NATURE, "Snow", "Flakes that fall anywhere", &[("size", N(20.0)), ("lightest", N(60.0)), ("tip", C("Snowflake")), ("follow", S(false)), ("spacing", N(120.0)), ("scatter", N(170.0)), ("sizeJitter", N(70.0)), ("angleJitter", N(100.0))]),
    preset(NATURE, "Rain", "Slanted streaks", &[("size", N(26.0)), ("lightest", N(70.0)), ("tip", C("Drop")), ("roundness", N(14.0)), ("angle", N(-70.0)), ("follow", S(false)), ("spacing", N(45.0)), ("scatter", N(190.0)), ("sizeJitter", N(55.0)), ("flowJitter", N(50.0))]),
    preset(NATURE, "Petals", "Flowers for a meadow", &[("size", N(24.0)), ("lightest", N(50.0)), ("tip", C("Flower")), ("follow", S(false)), ("spacing", N(105.0)), ("scatter", N(75.0)), ("sizeJitter", N(50.0)), ("angleJitter", N(100.0)), ("hue", N(14.0)), ("light", N(40.0))]),

    preset(DECOR, "Dashes", "A dashed line", &[("size", N(16.0)), ("lightest", N(100.0)), ("tip", C("Dash")), ("spacing", N(160.0))]),
    preset(DECOR, "Dots", "A dotted line", &[("size", N(8.0)), ("lightest", N(60.0)), ("tip", C("Dot")), ("spacing", N(190.0))]),
    preset(DECOR, "Rope", "Twisted strands", &[("size", N(20.0)), ("lightest", N(85.0)), ("tip", C("Strand")), ("spacing", N(64.0))]),
    preset(DECOR, "Chain", "Links that hang together", &[("size", N(24.0)), ("lightest", N(100.0)), ("tip", C("Ring")), ("roundness", N(62.0)), ("spacing", N(78.0))]),
    preset(DECOR, "Scales", "For fish and dragons", &[("size", N(26.0)), ("lightest", N(50.0)), ("tip", C("Scale")), ("spacing", N(62.0)), ("light", N(60.0))]),
    preset(DECOR, "Feathers", "One after the other", &[("size", N(44.0)), ("lightest", N(60.0)), ("tip", C("Feather")), ("spacing", N(88.0)), ("angleJitter", N(6.0))]),
    preset(DECOR, "Sparkles", "Magic dust in different sizes", &[("size", N(26.0)), ("lightest", N(40.0)), ("tip", C("Spark")), ("follow", S(false)), ("spacing", N(62.0)), ("scatter", N(120.0)), ("sizeJitter", N(85.0)), ("angleJitter", N(8.0)), ("light", N(55.0))]),
    preset(DECOR, "Stars", "All over the place", &[("size", N(24.0)), ("lightest", N(50.0)), ("tip", C("Star")), ("follow", S(false)), ("spacing", N(95.0)), ("scatter", N(70.0)), ("sizeJitter", N(60.0)), ("angleJitter", N(30.0)), ("hue", N(10.0))]),
    preset(DECOR, "Hearts", "They get larger when you press harder", &[("size", N(24.0)), ("lightest", N(35.0)), ("tip", C("Heart")), ("follow", S(false)), ("spacing", N(105.0)), ("scatter", N(35.0)), ("sizeJitter", N(35.0)), ("angleJitter", N(14.0))]),
    preset(DECOR, "Confetti", "Many colors, if yours isn't gray", &[("size", N(13.0)), ("lightest", N(70.0)), ("tip", C("Square")), ("roundness", N(55.0)), ("follow", S(false)), ("spacing", N(95.0)), ("count", N(2.0)), ("scatter", N(240.0)), ("sizeJitter", N(45.0)), ("angleJitter", N(100.0)), ("hue", N(100.0)), ("light", N(40.0))]),
    preset(DECOR, "Arrows", "Shows a direction", &[("size", N(18.0)), ("lightest", N(100.0)), ("tip", C("Chevron")), ("spacing", N(110.0))]),
];

#[cfg(test)]
mod tests {
    use super::super::stroke::BrushNode;
    use super::*;
    use studio_api::node::{Input, Interact, NodeType};
    use std::collections::BTreeSet;

    #[test]
    fn presets_only_have_settings_that_exist_and_values_that_fit() {
        let tool = BrushNode.describe().tools[0];
        let names: BTreeSet<&str> = PRESETS.iter().map(|p| p.name).collect();
        assert!(names.len() == PRESETS.len() && names.len() >= 60, "{}", names.len());
        for p in PRESETS {
            for (name, given) in p.values {
                let setting = tool.all_settings().find(|s| s.name == *name).unwrap_or_else(|| panic!("{}: {name}", p.name));
                let fits = match (setting.input, given) {
                    (Input::Number { min, max, .. }, N(n)) => (min..=max).contains(n),
                    (Input::Switch { .. }, S(_)) => true,
                    (Input::Choice { options }, C(c)) => options.contains(c),
                    _ => false,
                };
                assert!(fits, "{}: {name} can't be {given:?}", p.name);
            }
        }
        // Brushes under one heading are next to each other.
        let mut groups: Vec<&str> = PRESETS.iter().map(|p| p.group).collect();
        groups.dedup();
        assert_eq!(groups.len(), groups.iter().collect::<BTreeSet<_>>().len());
    }

    #[test]
    fn every_brush_shows_something_in_its_picture() {
        for p in PRESETS {
            let values = p.values.iter().map(|(name, v)| (name.to_string(), v.value())).collect();
            let picture = BrushNode.sample(BRUSH, &values, [0; 3], [96, 32]).unwrap();
            let covered = picture.iter().map(|c| f32::from(c[3]) / 255.0).sum::<f32>() / picture.len() as f32;
            assert!((0.004..0.8).contains(&covered), "{}: {covered}", p.name);
        }
    }
}
