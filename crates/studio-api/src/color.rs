//! Colors, and the pickers they come from.
//!
//! Anything with a color saves which picker made it and that picker's own
//! values. The color itself is worked out each time it is shown, so when a
//! color model changes, everything that uses it follows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use studio_model::json::{Object, Value};
use studio_model::{Color, ColorModel, Id, Record, commands as cmd, sorted_models};

/// Linear RGBA, not multiplied by alpha. Channels can be above 1.
pub type Rgba = [f32; 4];

/// Shown for colors that can't be found. It is hard to overlook.
pub const MISSING: Rgba = [1.0, 0.0, 1.0, 1.0];

/// A color without a picker.
pub fn fixed(rgba: Rgba) -> Color {
    Color::Fixed { space: "linear-srgb".into(), rgba }
}

/// Channels from 0 to 1, as image files and screens have them.
pub fn to_linear(n: f32) -> f32 {
    if n <= 0.04045 { n / 12.92 } else { ((n + 0.055) / 1.055).powf(2.4) }
}
pub fn from_linear(n: f32) -> f32 {
    if n <= 0.0031308 { n.max(0.0) * 12.92 } else { 1.055 * n.powf(1.0 / 2.4) - 0.055 }
}

/// A picture, with ordinary sRGB pixels that aren't multiplied by alpha.
#[derive(PartialEq, Eq)]
pub struct Image {
    pub name: String,
    pub size: [usize; 2],
    pub pixels: Vec<[u8; 4]>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} ({} x {})", self.name, self.size[0], self.size[1])
    }
}

impl Image {
    pub fn read_png(name: &str, data: &[u8]) -> Result<Image, String> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let mut bytes = vec![0; reader.output_buffer_size().ok_or("it is too large")?];
        let info = reader.next_frame(&mut bytes).map_err(|e| e.to_string())?;
        let bytes = &bytes[..info.buffer_size()];
        let pixels = match info.color_type {
            png::ColorType::Rgba => bytes.as_chunks::<4>().0.to_vec(),
            png::ColorType::Rgb => bytes.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => bytes.as_chunks::<2>().0.iter().map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            _ => bytes.iter().map(|c| [*c, *c, *c, 255]).collect(),
        };
        Ok(Image { name: name.into(), size: [info.width as usize, info.height as usize], pixels })
    }

    pub fn pixel(&self, x: f32, y: f32) -> Option<Rgba> {
        let inside = |n: f32, size: usize| (n >= 0.0 && (n as usize) < size).then_some(n as usize);
        let (x, y) = (inside(x, self.size[0])?, inside(y, self.size[1])?);
        let [r, g, b, a] = self.pixels.get(y * self.size[0] + x)?.map(|n| f32::from(n) / 255.0);
        Some([to_linear(r), to_linear(g), to_linear(b), a])
    }
}

/// The PNG files in a project's `color-models` folder. Their file names are
/// their IDs, so a file can be changed or replaced by any program.
#[derive(Clone, Debug, Default)]
pub struct Images {
    found: BTreeMap<Id, Arc<Image>>,
    /// Each file's time and size when it was read.
    read: BTreeMap<PathBuf, (Option<SystemTime>, u64)>,
    problems: BTreeMap<PathBuf, String>,
}

impl Images {
    pub fn folder(project: &Path) -> PathBuf {
        project.join("color-models")
    }
    pub fn load(project: &Path) -> Images {
        let mut images = Images::default();
        images.refresh(project);
        images
    }

    /// Reads files that are new or have changed. Returns whether there were any.
    pub fn refresh(&mut self, project: &Path) -> bool {
        let files = std::fs::read_dir(Images::folder(project)).into_iter().flatten().flatten().map(|e| e.path());
        let files: Vec<PathBuf> = files.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))).collect();
        let mut changed = false;
        for path in &files {
            let Ok(info) = std::fs::metadata(path) else { continue };
            let state = (info.modified().ok(), info.len());
            if self.read.get(path) == Some(&state) {
                continue;
            }
            let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
            let read = std::fs::read(path).map_err(|e| e.to_string()).and_then(|data| Image::read_png(&stem, &data));
            changed = true;
            // A file that is still being written is read again once it has changed.
            self.read.insert(path.clone(), state);
            match read {
                Ok(image) => {
                    self.problems.remove(path);
                    self.found.insert(image_id(&stem), Arc::new(image));
                }
                // The last good version stays.
                Err(e) => drop(self.problems.insert(path.clone(), format!("{}: {e}", path.display()))),
            }
        }
        let gone: Vec<PathBuf> = self.read.keys().filter(|p| !files.contains(p)).cloned().collect();
        for path in gone {
            self.read.remove(&path);
            self.problems.remove(&path);
            if let Some(stem) = path.file_stem() {
                self.found.remove(&image_id(&stem.to_string_lossy()));
            }
            changed = true;
        }
        changed
    }

    /// Copies a PNG file into the project. Returns its ID.
    pub fn add(&mut self, project: &Path, file: &Path) -> Result<Id, String> {
        let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let stem = file.file_stem().map_or("model".into(), |s| s.to_string_lossy().into_owned());
        Image::read_png(&stem, &data).map_err(|e| format!("{} can't be used as a color model: {e}", file.display()))?;
        let folder = Images::folder(project);
        let base = image_id(&stem);
        let taken = |id: &Id| folder.join(format!("{id}.png")).exists();
        // The same file again is the same model.
        if std::fs::read(folder.join(format!("{base}.png"))).is_ok_and(|old| old == data) {
            return Ok(base);
        }
        let numbered = |n: u32| Id::parse(&format!("{base}-{n}")).unwrap_or_else(|| Id::new("model"));
        let id = std::iter::once(base.clone()).chain((2..).map(numbered)).find(|id| !taken(id)).expect("there is always another number");
        std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(folder.join(format!("{id}.png")), data)).map_err(|e| e.to_string())?;
        self.refresh(project);
        Ok(id)
    }

    pub fn all(&self) -> &BTreeMap<Id, Arc<Image>> {
        &self.found
    }
    pub fn problems(&self) -> impl Iterator<Item = &String> {
        self.problems.values()
    }
}

/// `Hero Colors.png` becomes `model-hero-colors`. A name that already fits stays.
fn image_id(stem: &str) -> Id {
    if let Some(id) = Id::parse(stem).filter(|id| *id != Id::root()) {
        return id;
    }
    let plain: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let words: Vec<&str> = plain.split('-').filter(|w| !w.is_empty()).collect();
    let mut text = format!("model-{}", words.join("-"));
    text.truncate(56);
    Id::parse(text.trim_end_matches('-')).unwrap_or_else(|| {
        // Names in other scripts still need an ID that stays the same.
        let sum = stem.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
        Id::parse(&format!("model-{sum:x}")).expect("a valid ID")
    })
}

/// The colors of a project, for pickers.
#[derive(Clone, Copy)]
pub struct Swatches<'a> {
    pickers: &'a dyn Pickers,
    /// Lists of named colors.
    pub models: &'a BTreeMap<Id, ColorModel>,
    /// Pictures to take colors from.
    pub images: &'a BTreeMap<Id, Arc<Image>>,
}

impl<'a> Swatches<'a> {
    pub fn new(pickers: &'a dyn Pickers, models: &'a BTreeMap<Id, ColorModel>, images: &'a BTreeMap<Id, Arc<Image>>) -> Swatches<'a> {
        Swatches { pickers, models, images }
    }

    pub fn pickers(&self) -> &'a dyn Pickers {
        self.pickers
    }

    /// What a color is now, or why it can't be shown.
    pub fn resolve(&self, color: &Color) -> Result<Rgba, String> {
        let rgba = match color {
            Color::Fixed { space, rgba } => in_space(space, *rgba)?,
            Color::Named { model, color } => find_named(self, model, color)?,
            Color::Picked { picker, version, params } => {
                let found = self.pickers.picker(picker, *version);
                found.ok_or_else(|| format!("the color picker {picker}@{version} is not installed"))?.resolve(params, self)?
            }
        };
        if rgba.iter().all(|n| n.is_finite()) { Ok(rgba) } else { Err("this color isn't a number".into()) }
    }

    /// The first named color that fits.
    pub fn find(&self, wanted: impl Fn(&str) -> bool) -> Option<Color> {
        sorted_models(self.models).into_iter().find_map(|(model, m)| {
            let color = m.sorted().into_iter().find(|(_, c)| wanted(&c.name))?.0;
            Some(named(model, color))
        })
    }
}

pub fn in_space(space: &str, rgba: Rgba) -> Result<Rgba, String> {
    if space == "linear-srgb" { Ok(rgba) } else { Err(format!("color space \"{space}\" is not supported yet")) }
}

pub fn find_named(colors: &Swatches, model: &Id, color: &Id) -> Result<Rgba, String> {
    // It may have moved to another group since.
    let (_, found) = cmd::group_of(colors.models, model, color).ok_or("this named color was deleted")?;
    in_space(&found.space, found.rgba)
}

/// The picker of a color, and its values. Colors from before there were pickers
/// belong to the ones that replaced them.
pub fn picker_of(color: &Color) -> (&str, u32, Object) {
    match color {
        Color::Picked { picker, version, params } => (picker, *version, params.clone()),
        Color::Fixed { .. } => (WHEEL, 1, color.write().into_object().unwrap_or_default()),
        Color::Named { .. } => (NAMED, 1, color.write().into_object().unwrap_or_default()),
    }
}

/// The color pickers that are there.
pub trait Pickers {
    /// All of them, in the order they were added.
    fn pickers(&self) -> Vec<&dyn ColorPicker>;
    fn picker(&self, id: &str, version: u32) -> Option<&dyn ColorPicker> {
        self.pickers().into_iter().find(|p| p.id() == id && p.version() == version)
    }
}

/// A way to choose colors, built in or not. It says what to show, and the
/// program shows it. What it saves with a color can be anything.
pub trait ColorPicker: Send + Sync {
    /// A permanent name such as `acme.mixer`.
    fn id(&self) -> &str;
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> &str;

    /// The color that saved values stand for, or why there is none.
    fn resolve(&self, params: &Object, colors: &Swatches) -> Result<Rgba, String>;

    /// The values to start with when the user changes to this picker. It should
    /// stay as close to the color before as it can. Without any, the color stays
    /// as it is until the user chooses something in this picker.
    fn start(&self, from: Rgba, colors: &Swatches) -> Object;

    /// What to show for a color, from top to bottom.
    fn view(&self, params: &Object, colors: &Swatches) -> Vec<Widget>;

    /// The new values after the user did something, or `None` for no change.
    fn input(&self, params: &Object, input: &PickerInput, colors: &Swatches) -> Option<Object>;
}

/// A part of a picker. `id` is any number that tells the picker which one it is.
#[derive(Clone, Debug)]
pub enum Widget {
    /// A picture to click or drag on, with a mark at a pixel. It is made smaller
    /// to fit, or can be shown at `width` points.
    Image { id: usize, image: Arc<Image>, mark: Option<[f32; 2]>, width: Option<f32> },
    /// The colors along the slider, in linear RGBA, can be empty.
    Slider { id: usize, label: String, value: f32, min: f32, max: f32, colors: Vec<Rgba> },
    /// One of several names.
    Choice { id: usize, label: String, options: Vec<String>, chosen: usize },
    /// Small squares to click.
    Colors { id: usize, colors: Vec<(String, Rgba)>, chosen: Option<usize> },
    /// The project's groups of named colors, where the user can also add, change
    /// and arrange them. `chosen` is a group and the color in it.
    Named { id: usize, chosen: Option<(Id, Id)> },
    /// Lets the user add PNG files to the project's color models.
    AddImages { id: usize, label: String },
    Text(String),
}

/// What the user did in a picker.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PickerInput {
    /// A pixel of an image, which can have a fraction.
    Point { id: usize, at: [f32; 2] },
    Slide { id: usize, value: f32 },
    /// One of the names of a choice, or one of the colors.
    Choose { id: usize, index: usize },
    /// One of the named colors, and the group that it is in.
    Name { id: usize, group: Id, color: Id },
    /// Files were added. These are their IDs.
    Added { id: usize, images: Vec<Id> },
}

pub fn number(params: &Object, name: &str) -> Option<f32> {
    params.iter().find(|(key, _)| key == name)?.1.as_float().ok()
}
pub fn with(params: &Object, changes: impl IntoIterator<Item = (&'static str, Value)>) -> Object {
    let mut out = params.clone();
    for (name, value) in changes {
        match out.iter_mut().find(|(key, _)| key == name) {
            Some((_, old)) => *old = value,
            None => out.push((name.into(), value)),
        }
    }
    out
}

/// The picker that colors without another one get.
pub const WHEEL: &str = "core.wheel";
pub const NAMED: &str = "core.named";

/// A color from the wheel.
pub fn wheel(rgba: Rgba) -> Color {
    Color::Picked { picker: WHEEL.into(), version: 1, params: Hsl::from(rgba).save() }
}

/// One of the project's named colors.
pub fn named(model: &Id, color: &Id) -> Color {
    Color::Picked { picker: NAMED.into(), version: 1, params: place(model, color) }
}

/// Hue in degrees, and the rest from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsl {
    pub hue: f32,
    pub saturation: f32,
    pub lightness: f32,
    pub alpha: f32,
}

impl Hsl {
    pub fn from([r, g, b, alpha]: Rgba) -> Hsl {
        let c = [r, g, b].map(|n| from_linear(n.clamp(0.0, 1.0)));
        let (high, low) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let (range, lightness) = (high - low, (high + low) / 2.0);
        if range <= 1e-6 {
            return Hsl { hue: 0.0, saturation: 0.0, lightness, alpha };
        }
        let hue = if high == c[0] {
            ((c[1] - c[2]) / range).rem_euclid(6.0)
        } else if high == c[1] {
            (c[2] - c[0]) / range + 2.0
        } else {
            (c[0] - c[1]) / range + 4.0
        };
        Hsl { hue: hue * 60.0, saturation: range / (1.0 - (2.0 * lightness - 1.0).abs()).max(1e-6), lightness, alpha }
    }

    pub fn srgb(self) -> [f32; 3] {
        let reach = self.saturation * self.lightness.min(1.0 - self.lightness);
        [0.0, 8.0, 4.0].map(|n| {
            let k = (n + self.hue / 30.0).rem_euclid(12.0);
            self.lightness - reach * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
        })
    }
    pub fn rgba(self) -> Rgba {
        let [r, g, b] = self.srgb().map(to_linear);
        [r, g, b, self.alpha]
    }

    pub fn read(params: &Object) -> Result<Hsl, String> {
        // A color from before there were pickers.
        if let Ok(Color::Fixed { space, rgba }) = <Color as studio_model::Record>::read(Value::Object(params.clone())) {
            return in_space(&space, rgba).map(Hsl::from);
        }
        let read = |name: &str, default: f32, max: f32| number(params, name).unwrap_or(default).clamp(0.0, max);
        Ok(Hsl {
            hue: number(params, "hue").unwrap_or(0.0).rem_euclid(360.0),
            saturation: read("saturation", 0.0, 1.0),
            lightness: read("lightness", 0.0, 1.0),
            alpha: read("alpha", 1.0, 1.0),
        })
    }
    pub fn save(self) -> Object {
        let all = [("hue", self.hue), ("saturation", self.saturation), ("lightness", self.lightness), ("alpha", self.alpha)];
        all.map(|(name, n)| (name.to_string(), Value::float(n))).to_vec()
    }
}

/// What the picker with the named colors saves.
pub fn place(model: &Id, color: &Id) -> Object {
    vec![("model".into(), Value::id(model)), ("color".into(), Value::id(color))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_become_ids() {
        for (name, id) in [("Hero Colors (v2)", "model-hero-colors-v2"), ("hero-day", "hero-day"), ("con", "model-con")] {
            assert_eq!(image_id(name).as_str(), id);
        }
        assert_eq!(image_id("色"), image_id("色"));
        assert_ne!(image_id("色"), image_id("彩"));
    }
}
