//! Nodes that show pictures and videos from files.

use studio_api::{Description, Interact};
use studio_api::Area;
use studio_api::{Clip, MediaFile, MediaIs, MediaKind, Picture, Saved, Want};
use studio_api::node::{
    Changes, Done, Drag, Eval, Field, FieldInput, FieldKind, GpuType, GpuValue, Handle, Job, Line, Look, NodeType, Overlay, Role, Setting,
    Socket, Style, ValueType,
};
use studio_model::commands::{BITMAP, FILES};
use studio_model::json::Value;
use studio_model::{Art, Record, TIMING, files};

pub fn all() -> Vec<Box<dyn NodeType>> {
    vec![Box::new(Bitmap), Box::new(Series), Box::new(Video)]
}

const FIT: [&str; 3] = ["Fit the page", "Fill the page", "Actual size"];

/// The settings of all three for where the picture goes, and then more.
macro_rules! settings {
    ($($more:expr),*) => {
        const {
            &[
                $($more,)*
                Setting::choice("fit", "Size", &FIT).hint("How large the picture is before it is scaled"),
                Setting::number("x", "X", 0.0, 1.0).hint("From the middle of the page"),
                Setting::number("y", "Y", 0.0, 1.0).hint("From the middle of the page"),
                Setting::number("scale", "Scale %", 100.0, 0.25),
                Setting::switch("soft", "Smooth", true).hint("Turn this off to keep the pixels of pixel art sharp when it is enlarged"),
            ]
        }
    };
}

/// Where a picture of some size shows: its top left corner, and how large a pixel
/// of it is.
fn place(eval: &Eval, size: [f32; 2]) -> ([f32; 2], f32) {
    let ratio = [0, 1].map(|i| eval.page[i] / size[i].max(1.0));
    let base = match eval.choice("fit", &FIT) {
        0 => ratio[0].min(ratio[1]),
        1 => ratio[0].max(ratio[1]),
        _ => 1.0,
    };
    let scale = base * (eval.number("scale", 100.0) / 100.0).max(0.0001);
    let moved = [eval.number("x", 0.0), eval.number("y", 0.0)];
    ([0, 1].map(|i| eval.page[i] / 2.0 + moved[i] - size[i] * scale / 2.0), scale)
}

const PARAMS: &[(&str, GpuType)] = &[("picture", GpuType::Picture), ("place", GpuType::Vec4)];
const KERNEL: &str = "
fn sample(p: vec2f, ctx: Ctx) -> vec4f {
    return picture_at(params.picture, (p - params.place.xy) / params.place.z, params.place.w > 0.0);
}";

fn values(eval: &Eval, picture: Picture) -> Vec<GpuValue> {
    let ([x, y], scale) = place(eval, picture.size().unwrap_or([1.0; 2]));
    vec![GpuValue::Picture(picture), GpuValue::Vec4([x, y, scale, if eval.switch("soft", true) { 1.0 } else { 0.0 }])]
}

fn area(values: &[GpuValue]) -> Area {
    match values {
        [GpuValue::Picture(picture), GpuValue::Vec4([x, y, scale, _])] => match picture.size() {
            Some([w, h]) => Area { min: [*x, *y], max: [x + w * scale, y + h * scale] },
            None => Area::EMPTY,
        },
        _ => Area::EVERYWHERE,
    }
}

const MOVE: usize = 0;

/// The edge of the picture, with a handle in the middle and at each corner.
fn overlay(eval: &Eval, picture: &Picture) -> Overlay {
    let Some(size) = picture.size() else { return Overlay::default() };
    let ([x, y], scale) = place(eval, size);
    let [right, bottom] = [x + size[0] * scale, y + size[1] * scale];
    let corners = [[x, y], [right, y], [right, bottom], [x, bottom]];
    let line = Line { points: corners.into_iter().chain([corners[0]]).collect(), style: Style::Thin };
    let middle = Handle::new(MOVE, [(x + right) / 2.0, (y + bottom) / 2.0], Look::Move, "Move the picture");
    let sizes = corners.into_iter().enumerate().map(|(i, at)| Handle::new(i + 1, at, Look::Resize, "Make the picture larger or smaller"));
    Overlay { lines: vec![line], handles: [middle].into_iter().chain(sizes).collect() }
}

fn drag(eval: &Eval, picture: &Picture, drag: &Drag) -> Changes {
    let Some(size) = picture.size() else { return Changes::none() };
    let page = eval.page.map(|n| n / 2.0);
    if drag.handle == MOVE {
        return Changes::numbers([("x", drag.to[0] - page[0]), ("y", drag.to[1] - page[1])]);
    }
    let (_, scale) = place(eval, size);
    let middle = [page[0] + eval.number("x", 0.0), page[1] + eval.number("y", 0.0)];
    let to = (drag.to[0] - middle[0]).hypot(drag.to[1] - middle[1]);
    let now = scale * size[0].hypot(size[1]) / 2.0;
    let new = eval.number("scale", 100.0) * to / now;
    if new.is_finite() { Changes::numbers([("scale", new.max(0.1))]) } else { Changes::none() }
}

fn button(id: &str, label: &str, hint: &str) -> Field {
    Field { id: id.into(), label: label.into(), hint: hint.into(), kind: FieldKind::Button { enabled: true, warn: false } }
}

/// Says which file it is, and offers to copy one from outside into the project.
fn about(out: &mut Vec<Field>, file: &str, more: &str) {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    out.push(Field { id: "file".into(), label: format!("{name}{more}"), hint: file.into(), kind: FieldKind::Note });
    if files::is_external(file) {
        out.push(button("keep", "Copy into project", "This refers to a file outside the project. A copy in the project can't get lost"));
    }
}

fn ask(id: &'static str, kind: MediaKind) -> Changes {
    Changes { job: Some(Job::Files { id, kind, folder: false, several: false, keep: vec![] }), ..Changes::none() }
}

/// The picture of a drawing. It has cels like strokes do, and each can have its
/// own file.
pub struct Bitmap;

impl Bitmap {
    fn file<'a>(&self, eval: &Eval<'a>) -> Option<&'a str> {
        eval.art()?.picture.as_deref()
    }
    fn picture(&self, eval: &Eval) -> Picture {
        self.file(eval).map_or(Picture::default(), |file| eval.picture(&Want::File(file)))
    }
}

impl NodeType for Bitmap {
    fn describe(&self) -> Description {
        Description {
            label: "Bitmap".into(),
            group: "Drawing".into(),
            about: "A picture from a file on a drawing. Each drawing can have another one".into(),
            in_drawing: true,
            goes: studio_api::Goes::Back,
            files: vec![MediaKind::Picture].into(),
            inputs: const { &[Socket::new(TIMING, "Timing", ValueType::Timing)] }.into(),
            settings: settings!().into(),
            params: PARAMS.into(),
            kernel: KERNEL.into(),
            ..Description::new(BITMAP, Role::Source)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        values(eval, self.picture(eval))
    }
    fn area(&self, values: &[GpuValue], _input: Area) -> Area {
        area(values)
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Bitmap {
    fn overlay(&self, eval: &Eval) -> Overlay {
        overlay(eval, &self.picture(eval))
    }
    fn drag(&self, eval: &Eval, to: &Drag) -> Changes {
        drag(eval, &self.picture(eval), to)
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let mut out = vec![button("load", "Load picture...", "Put a picture on this frame. Several files go on this frame and the ones after it")];
        if let Some(file) = self.file(eval) {
            out.push(button("replace", "Replace...", "Use another file for this drawing, on every frame that shows it"));
            about(&mut out, file, "");
        }
        out
    }
    fn field(&self, eval: &Eval, id: &str, _input: &FieldInput) -> Changes {
        match id {
            "load" => Changes { job: Some(Job::Files { id: "load", kind: MediaKind::Picture, folder: false, several: true, keep: vec![] }), ..Changes::none() },
            "replace" => ask("replace", MediaKind::Picture),
            "keep" => {
                let keep = self.file(eval).map(String::from).into_iter().collect();
                Changes { job: Some(Job::Files { id: "replace", kind: MediaKind::Picture, folder: false, several: false, keep }), ..Changes::none() }
            }
            _ => Changes::none(),
        }
    }
    fn done(&self, eval: &Eval, done: &Done) -> Changes {
        let Done::Files { id, files } = done else { return Changes::none() };
        let mut found = files.iter().filter_map(|f| if let MediaIs::Picture { file } = &f.what { Some(file.clone()) } else { None });
        // An empty drawing gets the picture on all of its frames.
        let art = eval.art().filter(|a| id == "replace" || files.len() == 1 && a.picture.is_none());
        match art {
            Some(art) => found.next().map_or(Changes::none(), |file| Changes::draw("Load picture", Art { picture: Some(file), ..art.clone() })),
            None => Changes { pictures: found.collect(), ..Changes::none() },
        }
    }
    fn copy(&self, eval: &Eval) -> Option<Value> {
        Some(Art { picture: Some(self.file(eval)?.into()), ..Art::default() }.write())
    }
    fn paste(&self, eval: &Eval, copied: &Value) -> Changes {
        let Some(art) = eval.art() else { return Changes::say("There is no drawing on this frame") };
        match Art::read(copied.clone()).ok().and_then(|a| a.picture) {
            Some(picture) => Changes::draw("Paste picture", Art { picture: Some(picture), ..art.clone() }),
            None => Changes::say("There is no picture in what was copied"),
        }
    }
    fn clear(&self, eval: &Eval) -> Changes {
        eval.art().map_or(Changes::none(), |art| Changes::draw("Clear picture", Art { picture: None, ..art.clone() }))
    }
}

/// How many frames of the files are skipped, as a field. It belongs to the block,
/// so that copies of it can show different parts.
fn offset(eval: &Eval) -> Field {
    Field {
        id: "from".into(),
        label: "Offset".into(),
        hint: "How many frames are skipped at the start. Below 0, it starts later".into(),
        kind: FieldKind::Number { value: eval.from as f32, min: -100_000.0, max: 100_000.0 },
    }
}
fn set_offset(input: &FieldInput) -> Changes {
    match input {
        FieldInput::Number(n) => Changes { from: Some(n.round() as i32), ..Changes::none() },
        _ => Changes::none(),
    }
}

const BEYOND: [&str; 3] = ["Last picture stays", "Repeats", "Nothing shows"];
const AFTER: Setting = Setting::choice("after", "At the end", &BEYOND);

/// Which picture shows, of `count`. Before the first one, that depends on the
/// setting as well.
fn within(eval: &Eval, at: i64, count: usize) -> Option<usize> {
    let count = count as i64;
    let index = match eval.choice("after", &BEYOND) {
        0 => at.clamp(0, count - 1),
        1 => at.rem_euclid(count),
        _ => at,
    };
    (0..count).contains(&index).then_some(index as usize)
}

/// Frames of the project since the files started.
fn since(eval: &Eval) -> i64 {
    eval.time.floor() as i64 + i64::from(eval.from)
}

/// Saves what the user picked. The first time, the block gets as long as that is.
fn save(eval: &Eval, file: &MediaFile, length: f64) -> Changes {
    let first = eval.value(FILES).is_none();
    let length = (length.ceil().clamp(1.0, 1e6) as i32).saturating_sub(eval.from).max(1);
    Changes { length: first.then_some(length), name: Some(file.name.clone()), label: Some("Choose files"), ..Changes::none().save(FILES, file.what.write()) }
}

/// Pictures that follow each other.
struct Series;

impl Series {
    fn picture(&self, eval: &Eval) -> Picture {
        let Some(Saved::Series { folder, files }) = eval.value(FILES).and_then(Saved::read) else { return Picture::default() };
        let hold = eval.number("hold", 1.0).round().max(1.0) as i64;
        let index = within(eval, since(eval).div_euclid(hold), files.len());
        index.map_or(Picture::default(), |index| eval.picture(&Want::Series { folder, files: &files, index }))
    }
}

impl NodeType for Series {
    fn describe(&self) -> Description {
        Description {
            label: "Bitmap Sequence".into(),
            group: "Media".into(),
            about: "Plays pictures from files, one after the other".into(),
            files: vec![MediaKind::Series].into(),
            settings: settings!(Setting::count("hold", "Hold", 1.0, 1.0, 100.0).hint("For how many frames each picture stays"), AFTER).into(),
            params: PARAMS.into(),
            kernel: KERNEL.into(),
            ..Description::new("core.bitmapSequence", Role::Source)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        values(eval, self.picture(eval))
    }
    fn area(&self, values: &[GpuValue], _input: Area) -> Area {
        area(values)
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Series {
    fn overlay(&self, eval: &Eval) -> Overlay {
        overlay(eval, &self.picture(eval))
    }
    fn drag(&self, eval: &Eval, to: &Drag) -> Changes {
        drag(eval, &self.picture(eval), to)
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let mut out = vec![
            button("files", "Choose pictures...", "Pick the first of a numbered series, or select several files"),
            button("folder", "Choose folder...", "Use every picture in a folder, in the order of their names"),
        ];
        if let Some(Saved::Series { folder, files }) = eval.value(FILES).and_then(Saved::read) {
            out.push(offset(eval));
            about(&mut out, folder, &format!(" ({} pictures)", files.len()));
        }
        out
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        let files = |folder, keep| Changes { job: Some(Job::Files { id: "files", kind: MediaKind::Series, folder, several: true, keep }), ..Changes::none() };
        match (id, eval.value(FILES).and_then(Saved::read)) {
            ("files", _) => files(false, vec![]),
            ("folder", _) => files(true, vec![]),
            ("from", _) => set_offset(input),
            ("keep", Some(Saved::Series { folder, files: names })) => files(false, names.iter().map(|n| format!("{folder}/{n}")).collect()),
            _ => Changes::none(),
        }
    }
    fn done(&self, eval: &Eval, done: &Done) -> Changes {
        let Done::Files { files, .. } = done else { return Changes::none() };
        match files.first() {
            Some(file @ MediaFile { what: MediaIs::Series { files, .. }, .. }) => save(eval, file, files.len() as f64 * f64::from(eval.number("hold", 1.0).round().max(1.0))),
            _ => Changes::none(),
        }
    }
}

/// The pictures of a video file. They keep their speed, whatever the frame rate of
/// the project is.
struct Video;

impl Video {
    /// Frames of the video for each frame of the project.
    fn pace(eval: &Eval, clip: &Clip) -> f64 {
        let rate = |r: [u32; 2]| f64::from(r[0].max(1)) / f64::from(r[1].max(1));
        rate(clip.rate) / rate(eval.rate) * f64::from(eval.number("speed", 100.0).max(1.0)) / 100.0
    }
    fn picture(&self, eval: &Eval) -> Picture {
        let Some(Saved::Video { file, clip }) = eval.value(FILES).and_then(Saved::read) else { return Picture::default() };
        // Rates such as 24000/1001 can come out just below a whole number.
        let at = (since(eval) as f64 * Self::pace(eval, &clip) + 1e-4).floor() as i64;
        let index = within(eval, at, clip.frames as usize);
        index.map_or(Picture::default(), |index| eval.picture(&Want::Video { file, clip, index: index as u32 }))
    }
}

impl NodeType for Video {
    fn describe(&self) -> Description {
        Description {
            label: "Video".into(),
            group: "Media".into(),
            about: "Plays a video from a file".into(),
            files: vec![MediaKind::Video].into(),
            settings: settings!(Setting { animates: false, ..Setting::size("speed", "Speed %", 100.0, 10.0, 1000.0) }, AFTER).into(),
            params: PARAMS.into(),
            kernel: KERNEL.into(),
            ..Description::new("core.video", Role::Source)
        }
    }
    fn evaluate(&self, eval: &Eval) -> Vec<GpuValue> {
        values(eval, self.picture(eval))
    }
    fn area(&self, values: &[GpuValue], _input: Area) -> Area {
        area(values)
    }
    fn interact(&self) -> Option<&dyn Interact> {
        Some(self)
    }
}

impl Interact for Video {
    fn overlay(&self, eval: &Eval) -> Overlay {
        overlay(eval, &self.picture(eval))
    }
    fn drag(&self, eval: &Eval, to: &Drag) -> Changes {
        drag(eval, &self.picture(eval), to)
    }
    fn fields(&self, eval: &Eval) -> Vec<Field> {
        let mut out = vec![button("files", "Choose video...", "Pick a video file")];
        if let Some(Saved::Video { file, clip }) = eval.value(FILES).and_then(Saved::read) {
            out.push(offset(eval));
            let rate = (f64::from(clip.rate[0]) / f64::from(clip.rate[1]) * 100.0).round() / 100.0;
            about(&mut out, file, &format!(" ({rate} fps, {} frames)", clip.frames));
        }
        out
    }
    fn field(&self, eval: &Eval, id: &str, input: &FieldInput) -> Changes {
        match (id, eval.value(FILES).and_then(Saved::read)) {
            ("files", _) => ask("files", MediaKind::Video),
            ("from", _) => set_offset(input),
            ("keep", Some(Saved::Video { file, .. })) => {
                Changes { job: Some(Job::Files { id: "files", kind: MediaKind::Video, folder: false, several: false, keep: vec![file.into()] }), ..Changes::none() }
            }
            _ => Changes::none(),
        }
    }
    fn done(&self, eval: &Eval, done: &Done) -> Changes {
        let Done::Files { files, .. } = done else { return Changes::none() };
        match files.first() {
            Some(file @ MediaFile { what: MediaIs::Video { clip, .. }, .. }) => save(eval, file, f64::from(clip.frames) / Self::pace(eval, clip) - 1e-4),
            _ => Changes::none(),
        }
    }
}
