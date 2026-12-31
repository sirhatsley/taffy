# Nodes

What there is, and what could be added. The candidates come from the lists of nodes in Blender's compositor and in Toon Boom Harmony, checked against how this program draws: each sample of a pixel goes through the graph on its own, from the picture back to the drawings.

## Built

| Group | Nodes |
|---|---|
| Drawing | Brush, Sketch, Fill, Drawing Pegs, Bitmap, Lip-Sync, Draw On |
| Media | Bitmap Sequence, Video |
| Composite | Composite, Cutter, Blend |
| Transform | Transform, Timed Transform, Flip, Crop, Corner Pin, Tile, Kaleidoscope, Camera Shake |
| Distort | Twirl, Wave, Ripple, Turbulence, Lens Distortion, Polar Coordinates, Displace by Picture |
| Deform | Curve deform, Mesh warp, Displacement Brush, Line boil |
| Color | Brightness/Contrast, Hue/Saturation, Exposure/Gamma, Levels, Color Balance, Temperature, Invert, Grayscale, Sepia, Tint, Color Override, Color Scale, Posterize, Threshold, Gradient Map, Color Ramp, Replace Color, Color Key, Tone Map, Split Toning, Vibrance, Channel Mixer, Dither, Halftone |
| Matte | Matte Composite, Set Opacity, Luminance Key, Difference Key, Grow/Shrink, Feather |
| Light | Tone, Highlight, Glow, Drop Shadow |
| Filter | Opacity, Fast blur, Directional Blur, Zoom Blur, Spin Blur, Sharpen, Outline, Pixelate, Chromatic Aberration, Film Grain, Vignette |
| Generate | Solid color, Gradient, Noise, Clouds, Voronoi, Checker, Brick, Stripes, Rectangle, Ellipse, Starburst, Lens Flare |
| Pegs, Constraints | Peg, Get Peg, Path Peg, Follow Peg, Spring Constraint, Two-Point Constraint |
| Time | Hold |
| Values, Math | Numbers, points, colors, Timing Marks, and calculating with them |

**Cutter, Blend, Tone, Highlight, Matte Composite, Set Opacity and Difference Key** have a second picture as an input. What is connected there no longer shows by itself, and can still be drawn on. Without anything connected, Tone and Highlight change the whole picture.

**Transform and Distort** nodes let you draw on the picture as it shows, with these exceptions: Tile and Kaleidoscope only inside the piece that is repeated, Polar Coordinates not at all, and Displace by Picture as if it weren't there. Wave, Ripple, Turbulence and Camera Shake move by themselves; a speed of 0, or an amount of 0 for the shake, keeps them still.

**Bitmap** shows the picture of a drawing, so it has cels like strokes do, each with its own file. **Bitmap Sequence** and **Video** play files from the start of their block, and an offset skips some of them. `PLAN.md` has more under "Pictures and videos".

**Timed Transform** applies the transformation of a **Peg** once more at every new drawing, or at every mark of a **Timing Marks** node. `PLAN.md` has more under "Moving in steps".

**Hold** shows each picture for several frames, for animating on twos and so on. `PLAN.md` has more under "Animating on twos".

**Generate** nodes need no input. One that is added in the graph shows behind everything that has a row, and one that is added on the timeline shows where its layer is. Pull a wire out of an input to add one just for that, such as a Gradient for Set Opacity. The shapes, Gradient, Checker, Brick, Starburst and Lens Flare have handles in the picture. Noise, Clouds and Voronoi can move by themselves.

**Color nodes** work on each layer by itself, so depth stays as it is. Halftone is an exception, since each dot goes by the color in its middle. **Filters** that look around need everything at once and give one layer.

## Possible with the node API as it is

| Group | Nodes | Notes |
|---|---|---|
| Filter | Bokeh Blur, blur by a matte, Edge Detection, Emboss, Kuwahara (a painted look), Anti-Flicker for lines | Kuwahara needs many places per sample, so it is slow |
| Light | Inner Shadow, Bevel, Rim Light, light from a direction | They feel out the shape's edge, like Outline |
| Combine | Image Switch, Dissolve, Wipe | Two pictures at most for now |
| Lines | Line Width, Rough Lines, Auto Patch | They use the curves of a Brush node, so they stay sharp |
| Time | Time Offset, Retime | As Hold does, a node can take its input from another frame |
| Values | Wiggle, Oscillator, Map Range, Clamp, Look At, Two-Bone Arm | On the CPU, once per frame |
| Deform | Envelope, Bend, Wave Deform | |

## Possible after a change to the API

| Nodes | What is missing |
|---|---|
| Echo, Motion Blur | Asking for the input on several frames |
| Color Curves, Hue Curves | A setting that is a curve, and its editor |
| Audio Level | Giving nodes the loudness of a sound |
| Color Selector, by the project's named colors | Letting shaders know which color a shape has |
| Switches between more than two pictures | More than two pictures in a node |
| Focus, blur by depth | Reading a layer's depth |

## Not a good fit

Denoise, Inpaint, Normalize and automatic levels need a finished picture before they can start, which one sample doesn't have. They could only come as steps after the whole picture. Tracking, 3D models, Cryptomatte and particles are beyond a 2D program that draws curves.

## Sources

- [Blender 5.2: Compositor nodes](https://docs.blender.org/manual/en/5.2/compositing/types/index.html)
- [Harmony 20: Node Library view](https://docs.toonboom.com/help/harmony-20/premium/reference/view/node-library-view.html)
- [Affinity: Liquify](https://www.affinity.studio/help/filters-filter-liquify/)
- [Rhubarb Lip Sync](https://github.com/DanielSWolf/rhubarb-lip-sync)
