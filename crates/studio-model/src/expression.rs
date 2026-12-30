//! Small formulas for keyframes, such as `value + wave(24, 10)`.
//!
//! Angles are in degrees, as everywhere in the program. Every formula gives one
//! number, and always the same one for the same frame.

use std::fmt;
use std::sync::Arc;

/// What a formula can use.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scope {
    /// The frame of the scene, where the first one is 1.
    pub frame: f32,
    /// Frames since the start of the block, or of the scene for a node that is
    /// only in the graph. The first one is 0.
    pub t: f32,
    /// The number that the keyframe has besides the formula.
    pub value: f32,
}

/// The names that a formula can use, and what they are.
pub const NAMES: &[(&str, &str)] = &[
    ("t", "Frames since the start of the block, from 0"),
    ("frame", "The frame of the scene, from 1"),
    ("value", "The number that the keyframe itself has"),
    ("pi", "3.14159..."),
];

/// The functions, with what goes into them, and what they do.
pub const FUNCTIONS: &[(&str, &str)] = &[
    ("wave(length, amount)", "Goes up and down by amount, once in length frames"),
    ("wiggle(length, amount)", "Wanders around at random, with a new direction every length frames. A third number gives another path"),
    ("loop(length)", "Counts from 0 to 1 over length frames, and starts over"),
    ("pingpong(length)", "Goes from 0 to 1 and back over length frames"),
    ("ramp(from, to)", "Goes from 0 to 1 between two values of t, and stays there"),
    ("mix(a, b, part)", "From a to b, where part goes from 0 to 1"),
    ("smooth(x)", "Makes 0 to 1 start and end gently"),
    ("bounce(x)", "Makes 0 to 1 land with a few bounces"),
    ("random(n)", "A number from 0 to 1 that is different for each whole n"),
    ("if(a > b, x, y)", "x where the comparison is true, and otherwise y"),
    ("clamp(x, low, high)", "Keeps x between two limits"),
    ("step(x, size)", "Rounds x down to steps of a size"),
    ("min(a, b), max(a, b)", "The lower or the higher one"),
    ("sin(x), cos(x), tan(x)", "With angles in degrees"),
    ("abs, sign, sqrt, floor, ceil, round, exp, log, pow(x, y), mod(x, y)", "As in any calculator"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Less,
    More,
    AtMost,
    AtLeast,
    Same,
    Differs,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Name {
    T,
    Frame,
    Value,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Function {
    Wave,
    Wiggle,
    Loop,
    Pingpong,
    Ramp,
    Mix,
    Smooth,
    Bounce,
    Random,
    If,
    Clamp,
    Step,
    Min,
    Max,
    Sin,
    Cos,
    Tan,
    Abs,
    Sign,
    Sqrt,
    Floor,
    Ceil,
    Round,
    Exp,
    Log,
    Pow,
    Mod,
}

impl Function {
    /// The function with a name, and how many numbers it takes at least and at most.
    fn find(name: &str) -> Option<(Function, usize, usize)> {
        use Function::*;
        Some(match name {
            "wave" => (Wave, 2, 2),
            "wiggle" => (Wiggle, 2, 3),
            "loop" => (Loop, 1, 1),
            "pingpong" => (Pingpong, 1, 1),
            "ramp" => (Ramp, 2, 2),
            "mix" => (Mix, 3, 3),
            "smooth" => (Smooth, 1, 1),
            "bounce" => (Bounce, 1, 1),
            "random" => (Random, 1, 1),
            "if" => (If, 3, 3),
            "clamp" => (Clamp, 3, 3),
            "step" => (Step, 2, 2),
            "min" => (Min, 2, 8),
            "max" => (Max, 2, 8),
            "sin" => (Sin, 1, 1),
            "cos" => (Cos, 1, 1),
            "tan" => (Tan, 1, 1),
            "abs" => (Abs, 1, 1),
            "sign" => (Sign, 1, 1),
            "sqrt" => (Sqrt, 1, 1),
            "floor" => (Floor, 1, 1),
            "ceil" => (Ceil, 1, 1),
            "round" => (Round, 1, 1),
            "exp" => (Exp, 1, 1),
            "log" => (Log, 1, 1),
            "pow" => (Pow, 2, 2),
            "mod" => (Mod, 2, 2),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Number(f64),
    Name(Name),
    Minus(Box<Part>),
    Not(Box<Part>),
    Two(Op, Box<Part>, Box<Part>),
    Call(Function, Vec<Part>),
}

/// A formula as someone typed it. One with a mistake is kept, and has no value.
#[derive(Clone, Debug)]
pub struct Expression {
    text: Arc<str>,
    read: Arc<Result<Part, String>>,
}

impl PartialEq for Expression {
    fn eq(&self, other: &Expression) -> bool {
        self.text == other.text
    }
}

impl fmt::Display for Expression {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// So that nobody can make the program run out of stack.
const DEEPEST: u32 = 60;

impl Expression {
    pub fn new(text: &str) -> Expression {
        let text = text.trim();
        Expression { text: text.into(), read: Arc::new(read(text)) }
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    /// What is wrong with it, for the user.
    pub fn problem(&self) -> Option<&str> {
        self.read.as_ref().as_ref().err().map(String::as_str)
    }
    /// The number that it gives. `None` if there is a mistake in it, or if it is
    /// something like a division by zero.
    pub fn at(&self, scope: Scope) -> Option<f32> {
        let n = work_out(self.read.as_ref().as_ref().ok()?, &scope) as f32;
        n.is_finite().then_some(n)
    }
}

fn is(yes: bool) -> f64 {
    f64::from(u8::from(yes))
}
fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
/// A number from 0 to 1 for each pair of whole numbers.
fn random(n: f64, path: f64) -> f64 {
    // SplitMix64, which has no visible pattern for neighbors.
    let mut x = (n.round() as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (path.round() as i64 as u64).wrapping_mul(0xd1b5_4a32_d192_ed03);
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}
/// Falls to 1 and bounces three times.
fn bounce(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    let (a, b) = (7.5625, 2.75);
    if x < 1.0 / b {
        a * x * x
    } else if x < 2.0 / b {
        a * (x - 1.5 / b).powi(2) + 0.75
    } else if x < 2.5 / b {
        a * (x - 2.25 / b).powi(2) + 0.9375
    } else {
        a * (x - 2.625 / b).powi(2) + 0.984375
    }
}

fn work_out(part: &Part, scope: &Scope) -> f64 {
    let t = f64::from(scope.t);
    match part {
        Part::Number(n) => *n,
        Part::Name(Name::T) => t,
        Part::Name(Name::Frame) => f64::from(scope.frame),
        Part::Name(Name::Value) => f64::from(scope.value),
        Part::Minus(a) => -work_out(a, scope),
        Part::Not(a) => is(work_out(a, scope) == 0.0),
        Part::Two(op, a, b) => {
            let (a, b) = (work_out(a, scope), work_out(b, scope));
            match op {
                Op::Add => a + b,
                Op::Sub => a - b,
                Op::Mul => a * b,
                Op::Div => a / b,
                Op::Rem => a.rem_euclid(b),
                Op::Pow => a.powf(b),
                Op::Less => is(a < b),
                Op::More => is(a > b),
                Op::AtMost => is(a <= b),
                Op::AtLeast => is(a >= b),
                Op::Same => is(a == b),
                Op::Differs => is(a != b),
                Op::And => is(a != 0.0 && b != 0.0),
                Op::Or => is(a != 0.0 || b != 0.0),
            }
        }
        Part::Call(function, all) => {
            // The part that isn't chosen may have no value.
            if let (Function::If, [test, yes, no]) = (function, &all[..]) {
                return work_out(if work_out(test, scope) != 0.0 { yes } else { no }, scope);
            }
            let n: Vec<f64> = all.iter().map(|a| work_out(a, scope)).collect();
            let part = |length: f64| (t / length).rem_euclid(1.0);
            match function {
                Function::Wave => (part(n[0]) * std::f64::consts::TAU).sin() * n[1],
                Function::Wiggle => {
                    let (at, path) = (t / n[0], n.get(2).copied().unwrap_or(0.0));
                    let ends = [at.floor(), at.floor() + 1.0].map(|i| random(i, path + 1.0) * 2.0 - 1.0);
                    (ends[0] + (ends[1] - ends[0]) * smooth(at - at.floor())) * n[1]
                }
                Function::Loop => part(n[0]),
                Function::Pingpong => 1.0 - (part(n[0]) * 2.0 - 1.0).abs(),
                Function::Ramp => ((t - n[0]) / (n[1] - n[0])).clamp(0.0, 1.0),
                Function::Mix => n[0] + (n[1] - n[0]) * n[2],
                Function::Smooth => smooth(n[0]),
                Function::Bounce => bounce(n[0]),
                Function::Random => random(n[0], 0.0),
                Function::If => f64::NAN,
                Function::Clamp => n[0].max(n[1]).min(n[2]),
                Function::Step => (n[0] / n[1]).floor() * n[1],
                Function::Min => n.iter().copied().fold(f64::INFINITY, f64::min),
                Function::Max => n.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                Function::Sin => n[0].to_radians().sin(),
                Function::Cos => n[0].to_radians().cos(),
                Function::Tan => n[0].to_radians().tan(),
                Function::Abs => n[0].abs(),
                Function::Sign => if n[0] == 0.0 { 0.0 } else { n[0].signum() },
                Function::Sqrt => n[0].sqrt(),
                Function::Floor => n[0].floor(),
                Function::Ceil => n[0].ceil(),
                Function::Round => n[0].round(),
                Function::Exp => n[0].exp(),
                Function::Log => n[0].ln(),
                Function::Pow => n[0].powf(n[1]),
                Function::Mod => n[0].rem_euclid(n[1]),
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Word(String),
    Sign(&'static str),
}

const SIGNS: [&str; 18] = ["<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "^", "(", ")", ",", "<", ">", "!"];

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
        } else if c.is_ascii_digit() || c == '.' {
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
            out.push(Token::Number(rest[..end].parse().map_err(|_| format!("\"{}\" isn't a number", &rest[..end]))?));
            rest = &rest[end..];
        } else if c.is_alphabetic() || c == '_' {
            let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
            out.push(Token::Word(rest[..end].to_string()));
            rest = &rest[end..];
        } else if let Some(sign) = SIGNS.into_iter().find(|s| rest.starts_with(s)) {
            out.push(Token::Sign(sign));
            rest = &rest[sign.len()..];
        } else {
            return Err(format!("\"{c}\" doesn't belong here"));
        }
    }
    Ok(out)
}

struct Reader {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    depth: u32,
}

fn read(text: &str) -> Result<Part, String> {
    let mut reader = Reader { tokens: tokens(text)?.into_iter().peekable(), depth: 0 };
    if reader.tokens.peek().is_none() {
        return Err("Type a formula, such as value + wave(24, 10)".into());
    }
    let part = reader.two(0)?;
    match reader.tokens.next() {
        Some(token) => Err(format!("{} doesn't belong here", shown(&token))),
        None => Ok(part),
    }
}

fn shown(token: &Token) -> String {
    match token {
        Token::Number(n) => format!("\"{n}\""),
        Token::Word(w) => format!("\"{w}\""),
        Token::Sign(s) => format!("\"{s}\""),
    }
}

/// How tightly an operator holds on to what is beside it.
fn strength(sign: &str) -> Option<(u8, Op)> {
    Some(match sign {
        "||" => (1, Op::Or),
        "&&" => (2, Op::And),
        "==" => (3, Op::Same),
        "!=" => (3, Op::Differs),
        "<" => (4, Op::Less),
        ">" => (4, Op::More),
        "<=" => (4, Op::AtMost),
        ">=" => (4, Op::AtLeast),
        "+" => (5, Op::Add),
        "-" => (5, Op::Sub),
        "*" => (6, Op::Mul),
        "/" => (6, Op::Div),
        "%" => (6, Op::Rem),
        "^" => (8, Op::Pow),
        _ => return None,
    })
}

impl Reader {
    fn takes(&mut self, sign: &'static str) -> bool {
        self.tokens.next_if_eq(&Token::Sign(sign)).is_some()
    }
    fn wants(&mut self, sign: &'static str) -> Result<(), String> {
        match self.tokens.next() {
            Some(Token::Sign(found)) if found == sign => Ok(()),
            Some(token) => Err(format!("Expected \"{sign}\" before {}", shown(&token))),
            None => Err(format!("A \"{sign}\" is missing at the end")),
        }
    }

    /// Parts joined by operators that are at least this strong.
    fn two(&mut self, least: u8) -> Result<Part, String> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("This formula is too complicated".into());
        }
        let mut left = self.one()?;
        let mut length = 0;
        while let Some(Token::Sign(sign)) = self.tokens.peek()
            && let Some((strength, op)) = strength(sign)
            && strength >= least
        {
            self.tokens.next();
            // A chain is as deep as it is long.
            length += 1;
            if length > 200 {
                return Err("This formula is too long".into());
            }
            // Powers go from right to left.
            let right = self.two(if op == Op::Pow { strength } else { strength + 1 })?;
            left = Part::Two(op, Box::new(left), Box::new(right));
        }
        self.depth -= 1;
        Ok(left)
    }

    fn one(&mut self) -> Result<Part, String> {
        match self.tokens.next() {
            None => Err("Something is missing at the end".into()),
            Some(Token::Number(n)) => Ok(Part::Number(n)),
            // -2^2 is -4.
            Some(Token::Sign("-")) => Ok(Part::Minus(Box::new(self.two(7)?))),
            Some(Token::Sign("+")) => self.two(7),
            Some(Token::Sign("!")) => Ok(Part::Not(Box::new(self.two(7)?))),
            Some(Token::Sign("(")) => {
                let part = self.two(0)?;
                self.wants(")")?;
                Ok(part)
            }
            Some(Token::Word(word)) => self.word(&word),
            Some(token) => Err(format!("{} doesn't belong here", shown(&token))),
        }
    }

    fn word(&mut self, word: &str) -> Result<Part, String> {
        let name = word.to_lowercase();
        if !self.takes("(") {
            return match &*name {
                "t" => Ok(Part::Name(Name::T)),
                "frame" => Ok(Part::Name(Name::Frame)),
                "value" => Ok(Part::Name(Name::Value)),
                "pi" => Ok(Part::Number(std::f64::consts::PI)),
                _ if Function::find(&name).is_some() => Err(format!("\"{word}\" needs brackets, such as {word}(...)")),
                _ => Err(format!("There is nothing called \"{word}\"")),
            };
        }
        let (function, least, most) = Function::find(&name).ok_or_else(|| format!("There is no function called \"{word}\""))?;
        let mut all = vec![];
        if !self.takes(")") {
            loop {
                all.push(self.two(0)?);
                if !self.takes(",") {
                    break;
                }
            }
            self.wants(")")?;
        }
        if all.len() < least || all.len() > most {
            let wanted = if least == most { least.to_string() } else { format!("{least} to {most}") };
            return Err(format!("\"{word}\" takes {wanted} number{}, separated by commas", if most == 1 { "" } else { "s" }));
        }
        Ok(Part::Call(function, all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, t: f32) -> f32 {
        let e = Expression::new(text);
        e.at(Scope { frame: t + 11.0, t, value: 5.0 }).unwrap_or_else(|| panic!("{text}: {:?}", e.problem()))
    }

    #[test]
    fn formulas_follow_the_usual_order() {
        for (text, is) in [
            ("1 + 2 * 3", 7.0),
            ("(1 + 2) * 3", 9.0),
            ("10 - 4 - 3", 3.0),
            ("2 ^ 3 ^ 2", 512.0),
            ("-2 ^ 2", -4.0),
            ("2 * -3", -6.0),
            ("-7 % 5", 3.0),
            ("value + frame - t", 16.0),
            ("if(t > 3 && value == 5, 1, 1/0)", 1.0),
            ("if(!(t > 3), 1/0, 2)", 2.0),
            ("min(4, 2, 3) + MAX(1, 9)", 11.0),
            ("clamp(12, 0, 10) + step(7.9, 2)", 16.0),
            ("round(sin(30) * 10)", 5.0),
            (".5 + 1.5", 2.0),
        ] {
            assert_eq!(at(text, 4.0), is, "{text}");
        }
    }

    #[test]
    fn helpers_move_as_they_say() {
        assert!((at("wave(24, 10)", 6.0) - 10.0).abs() < 1e-4 && at("wave(24, 10)", 24.0).abs() < 1e-4);
        assert_eq!([0.0, 6.0, 12.0, 18.0].map(|t| at("pingpong(12)", t)), [0.0, 1.0, 0.0, 1.0]);
        assert_eq!([0.0, 9.0, 12.0].map(|t| at("loop(12)", t)), [0.0, 0.75, 0.0]);
        assert_eq!([0.0, 5.0, 9.0].map(|t| at("ramp(4, 6)", t)), [0.0, 0.5, 1.0]);
        assert_eq!((at("bounce(0)", 0.0), at("bounce(1)", 0.0)), (0.0, 1.0));
        // A wiggle stays in its limits, is smooth, and is the same each time.
        let path: Vec<f32> = (0..400).map(|i| at("wiggle(8, 10)", i as f32 / 4.0)).collect();
        assert!(path.iter().all(|n| n.abs() <= 10.0) && path.windows(2).all(|w| (w[1] - w[0]).abs() < 1.2));
        assert!(path.iter().any(|n| *n > 4.0) && path.iter().any(|n| *n < -4.0));
        assert_ne!(at("wiggle(8, 10, 1)", 4.0), at("wiggle(8, 10, 2)", 4.0));
        assert!((0..50).all(|i| (0.0..1.0).contains(&at("random(t)", i as f32))));
    }

    #[test]
    fn mistakes_are_explained_and_have_no_value() {
        for (text, says) in [
            ("", "Type a formula"),
            ("1 +", "missing at the end"),
            ("(1 + 2", "\")\" is missing"),
            ("1 2", "\"2\" doesn't belong"),
            ("speed * 2", "nothing called \"speed\""),
            ("wobble(2)", "no function called \"wobble\""),
            ("wave(3)", "takes 2 numbers"),
            ("sin 3", "needs brackets"),
            ("1.2.3", "isn't a number"),
            ("3 $ 4", "\"$\""),
        ] {
            let e = Expression::new(text);
            assert!(e.problem().is_some_and(|p| p.contains(says)), "{text}: {:?}", e.problem());
            assert_eq!(e.at(Scope::default()), None);
        }
        assert_eq!(Expression::new("1 / t").at(Scope::default()), None);
        for deep in ["(".repeat(5000), "-".repeat(5000), "1+".repeat(5000), "2^".repeat(5000)] {
            assert!(Expression::new(&format!("{deep}1")).problem().is_some());
        }
        // Everything in the help can be used.
        for (name, _) in NAMES {
            assert_eq!(Expression::new(name).problem(), None);
        }
        let words = |text: &str| text.split(|c: char| !c.is_alphabetic()).filter(|w| w.len() > 1).map(String::from).collect::<Vec<_>>();
        let known = FUNCTIONS.iter().flat_map(|f| words(f.0)).filter(|w| Function::find(w).is_some()).count();
        assert_eq!(known, 27);
    }
}
