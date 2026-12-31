//! What each built-in node does, in a sentence. Nodes of plugins say so
//! themselves, with `NodeType::about`.

pub fn about(id: &str) -> &'static str {
    let Some(name) = id.strip_prefix("core.") else { return "" };
    match name {
        // Drawing
        "stroke" => "The strokes of a drawing, with a library of brushes. Its timing goes to the other parts",
        "sketch" => "Rough lines to work from, with the same brushes. They never show in a finished picture",
        "fill" => "The colored areas of a drawing",
        "drawingPeg" => "Named points on a drawing that other things can follow. Connect its output to them",
        "bitmap" => "A picture from a file on a drawing. Each drawing can have another one",
        // Media
        "bitmapSequence" => "Plays pictures from files, one after the other",
        "video" => "Plays a video from a file",
        "lipSync" => "Picks the drawing of a mouth on each frame by listening to a sound",
        "drawOn" => "Shows lines as if they were being drawn",
        // Composite
        "composite" => "Puts several pictures on top of each other",
        "cutter" => "Keeps only the part that is inside, or outside, a second picture",
        "blend" => "Mixes two pictures, such as by multiplying or adding them",
        // Transform
        "transform" => "Moves, turns and scales",
        "timedTransform" => "Moves, turns and scales once more at each new drawing or mark",
        "flip" => "Mirrors from left to right, or from top to bottom",
        "crop" => "Cuts off what is outside a frame",
        "cornerPin" => "Pulls the four corners to any place",
        "tile" => "Repeats the picture in rows and columns",
        "kaleidoscope" => "Mirrors one slice all around a point",
        "shake" => "Shakes like a camera held by hand",
        // Distort
        "twirl" => "Twists around a point",
        "wave" => "Bends in waves that can move by themselves",
        "ripple" => "Makes rings, like a stone in water",
        "turbulence" => "Wobbles everywhere, like heat or water",
        "lens" => "Bulges or pinches like a camera lens",
        "polar" => "Wraps the picture around a point, or unwraps it",
        "displaceBy" => "Moves parts of a picture by how bright another one is",
        // Deform
        "curve" => "Bends a drawing along a curve that you draw",
        "mesh" => "Warps a drawing with a grid of points",
        "displace" => "Pushes a drawing around with brushes",
        "boil" => "Moves lines a little, differently every few frames",
        // Color
        "brightnessContrast" => "Makes everything lighter or darker, and stronger or flatter",
        "hueSaturation" => "Turns colors around the wheel, and makes them stronger or paler",
        "exposure" => "Changes the light as a camera would",
        "levels" => "Sets what counts as black and as white",
        "colorBalance" => "Tints shadows, middle tones and light parts separately",
        "temperature" => "Makes colors warmer or cooler",
        "invert" => "Turns colors into their opposites",
        "grayscale" => "Takes the color away",
        "sepia" => "Looks like an old photograph",
        "tint" => "Colors dark and light parts with two colors",
        "colorOverride" => "Paints everything in one color",
        "colorScale" => "Multiplies red, green, blue and alpha",
        "posterize" => "Leaves only a few steps of each color",
        "threshold" => "Turns everything black or white",
        "gradientMap" => "Colors by brightness, from one color to another",
        "colorRamp" => "Colors by brightness, with several colors",
        "replaceColor" => "Swaps one color for another",
        "colorKey" => "Makes one color see-through",
        "toneMap" => "Fits very bright colors onto a normal screen",
        "splitToning" => "One color for the shadows, and one for the light parts",
        "vibrance" => "Makes pale colors stronger, and leaves strong ones alone",
        "channelMixer" => "Makes each of red, green and blue from the others",
        "dither" => "Few colors, with a pattern of dots in between",
        "halftone" => "Dots like in a printed comic",
        // Matte
        "matteComposite" => "Puts one picture over another only where a third one says so",
        "setAlpha" => "Makes a picture see-through by how bright another one is",
        "luminanceKey" => "Makes dark or light parts see-through",
        "differenceKey" => "Keeps only what differs from another picture",
        "growShrink" => "Makes shapes a little fatter or thinner",
        "feather" => "Softens the edge of shapes, and leaves the inside sharp",
        // Light
        "tone" => "Darkens the part inside a second picture, for shadows on a character",
        "highlight" => "Lightens the part inside a second picture",
        "glow" => "Lets bright parts shine",
        "shadow" => "Drops a shadow behind",
        // Filter
        "opacity" => "Fades everything in or out",
        "blur" => "Softens the picture",
        "directionalBlur" => "Smears in one direction, as when something is fast",
        "zoomBlur" => "Smears towards a point",
        "spinBlur" => "Smears around a point",
        "sharpen" => "Makes edges clearer",
        "outline" => "Draws a line around everything",
        "pixelate" => "Turns the picture into large squares",
        "chromaticAberration" => "Pulls red and blue apart, like a cheap lens",
        "grain" => "Adds the noise of film",
        "vignette" => "Darkens the corners",
        // Generate
        "solid" => "One color everywhere, for backgrounds",
        "gradient" => "Goes from one color to another",
        "noise" => "A soft random pattern",
        "clouds" => "Clouds or smoke, which can drift",
        "voronoi" => "A pattern of cells, like scales or cracked earth",
        "checker" => "A checkerboard",
        "brick" => "A wall of bricks",
        "stripes" => "Stripes at any angle",
        "rectangle" => "A box, with round corners if you like",
        "ellipse" => "A circle or an oval",
        "starburst" => "Rays or a star",
        "lensFlare" => "The spots of a bright light in a lens",
        // Pegs and constraints
        "getPeg" => "Gives the place of a drawing's peg to other nodes",
        "peg" => "A movement, turn and scale that you set by hand, for other nodes to use",
        "pathPeg" => "A peg that travels along a path that you draw",
        "followPeg" => "Moves, turns and scales together with a peg",
        "spring" => "Follows a peg late, goes too far, and settles",
        "twoPoints" => "Stretches between two pegs",
        // Values and math
        "number" => "A number that several settings can share",
        "point" => "A place, from two numbers",
        "color" => "A color that several settings can share",
        "timingMarks" => "Moments that you set on the timeline, for what needs a timing without a drawing",
        "time" => "The number of the frame",
        "math" => "Calculates with two numbers",
        "mixColors" => "A color between two others",
        "splitPoint" => "The two numbers of a place",
        "measure" => "How far apart two places are, and in which direction",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_node_says_what_it_does() {
        for node in crate::builtin::all() {
            assert!(!node.about().is_empty(), "{}", node.id());
        }
    }
}
