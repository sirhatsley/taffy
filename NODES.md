# Nodes

What there is, and what could be added. The candidates come from the lists of nodes in Blender's compositor and in Toon Boom Harmony, checked against how this program draws: each sample of a pixel goes through the graph on its own, from the picture back to the drawings.

## Built

| Group | Nodes |
|---|---|
| Drawing | Stroke, Sketch, Fill, Lip-Sync |
| Composite | Composite, Cutter, Blend |
| Transform | Transform |
| Deform | Curve deform, Mesh warp, Displacement Brush, Line boil |
| Color | Brightness/Contrast, Hue/Saturation, Exposure/Gamma, Levels, Color Balance, Temperature, Invert, Grayscale, Sepia, Tint, Color Override, Color Scale, Posterize, Threshold, Gradient Map, Replace Color, Color Key |
| Light | Tone, Highlight, Glow, Drop Shadow |
| Filter | Opacity, Fast blur, Directional Blur, Zoom Blur, Spin Blur, Sharpen, Outline, Pixelate, Chromatic Aberration, Film Grain, Vignette |
| Generate | Solid color |
| Pegs, Constraints | Get Peg, Follow peg, Spring constraint, Two-point constraint |
| Values, Math | Numbers, points, colors, and calculating with them |

**Cutter, Blend, Tone and Highlight** have a second picture as an input. What is connected there no longer shows by itself, and can still be drawn on. Without anything connected, Tone and Highlight change the whole picture.

**Color nodes** work on each layer by itself, so depth stays as it is. **Filters** that look around need everything at once and give one layer.

## Possible with the node API as it is

| Group | Nodes | Notes |
|---|---|---|
| Transform | Flip/Mirror, Crop, Corner Pin, Tile, Kaleidoscope, Camera Shake | Tools can work through all but Tile and Kaleidoscope |
| Distort | Twirl, Wave, Ripple, Turbulence, Lens Distortion, Polar Coordinates, Displace by a picture | Each is a formula for where a point comes from |
| Generate | Gradient, Noise, Clouds, Voronoi, Checker, Brick, Stripes, Rectangle, Ellipse, Starburst, Lens Flare | They have no input, so they are quick |
| Matte | Matte Composite (in, out, atop, xor), Set Alpha, Luminance Key, Difference Key, Grow/Shrink, Feather | Grow/Shrink works like Outline |
| Color | Color Ramp, Tone Map, Split Toning, Vibrance, Channel Mixer, Dither, Halftone | |
| Filter | Bokeh Blur, blur by a matte, Edge Detection, Emboss, Kuwahara (a painted look), Anti-Flicker for lines | Kuwahara needs many places per sample, so it is slow |
| Light | Inner Shadow, Bevel, Rim Light, light from a direction | They feel out the shape's edge, like Outline |
| Combine | Image Switch, Dissolve, Wipe | Two pictures at most for now |
| Lines | Draw On (a stroke appears along its length), Line Width, Rough Lines, Auto Patch | They use the curves of a Stroke node, so they stay sharp |
| Values | Wiggle, Oscillator, Map Range, Clamp, Look At, Follow Path, Two-Bone Arm | On the CPU, once per frame |
| Deform | Bones, Envelope, Bend, Wave Deform | |

## Possible after a change to the API

| Nodes | What is missing |
|---|---|
| Time Offset, Retime, Echo, Motion Blur | Asking for the input on another frame |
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
