use std::time::Duration;

/// Which frame is showing, and whether time is moving. Times are in seconds.
///
/// The frame is worked out from the clock, so a slow computer skips frames
/// instead of playing slowly.
pub struct Player {
    length: i32,
    /// Frames per second.
    rate: f64,
    frame: i32,
    /// When playing: the time and frame it started from.
    from: Option<(f64, i32)>,
}

impl Player {
    pub fn new(length: i32, rate: [u32; 2]) -> Player {
        let rate = f64::from(rate[0]) / f64::from(rate[1]);
        let rate = if rate.is_finite() && rate > 0.0 { rate } else { 24.0 };
        Player { length: length.max(1), rate, frame: 0, from: None }
    }

    pub fn frame(&self) -> i32 {
        self.frame
    }
    pub fn length(&self) -> i32 {
        self.length
    }
    /// Changes the length of the scene, and stays inside it.
    pub fn set_length(&mut self, length: i32) {
        if length != self.length {
            self.length = length.max(1);
            self.seek(self.frame);
        }
    }
    pub fn rate(&self) -> f64 {
        self.rate
    }
    pub fn playing(&self) -> bool {
        self.from.is_some()
    }

    pub fn play(&mut self, now: f64) {
        self.from = Some((now, self.frame));
    }
    pub fn pause(&mut self) {
        self.from = None;
    }

    /// Stops on a frame, or on the nearest one that exists.
    pub fn seek(&mut self, frame: i32) {
        self.pause();
        self.frame = frame.clamp(0, self.length - 1);
    }
    /// Stops, and moves some frames. Goes round at the ends.
    pub fn step(&mut self, by: i32) {
        self.seek((self.frame + by).rem_euclid(self.length));
    }

    /// Moves to the frame for this time.
    pub fn update(&mut self, now: f64) {
        if let Some((start, first)) = self.from {
            let passed = ((now - start) * self.rate + 1e-6).max(0.0) as i64;
            self.frame = ((i64::from(first) + passed) % i64::from(self.length)) as i32;
        }
    }

    /// Where it is, in frames, with the part of the frame that has passed.
    pub fn position(&self, now: f64) -> Option<f64> {
        let (start, first) = self.from?;
        Some((f64::from(first) + ((now - start) * self.rate).max(0.0)) % f64::from(self.length))
    }

    /// How long until the frame changes.
    pub fn next_change(&self, now: f64) -> Option<Duration> {
        let (start, _) = self.from?;
        let passed = ((now - start) * self.rate + 1e-6).max(0.0).floor();
        Some(Duration::from_secs_f64(((passed + 1.0) / self.rate - (now - start)).max(0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_the_clock_and_go_round() {
        let mut p = Player::new(48, [24, 1]);
        p.seek(46);
        p.play(100.0);
        let mut at = |now| {
            p.update(now);
            p.frame()
        };
        assert_eq!([at(100.0), at(100.04), at(100.05), at(100.09), at(102.0), at(3700.0)], [46, 46, 47, 0, 46, 46]);
        assert!(p.playing());
        p.step(-47);
        assert_eq!((p.frame(), p.playing()), (47, false));
        p.step(1);
        assert_eq!(p.frame(), 0);
        p.seek(900);
        assert_eq!(p.frame(), 47);
    }

    #[test]
    fn waking_at_the_next_change_shows_every_frame_once() {
        for rate in [[24, 1], [24000, 1001], [60, 1]] {
            let mut p = Player::new(100_000, rate);
            let mut now = 12345.678;
            p.play(now);
            for expected in 0..5000 {
                p.update(now);
                assert_eq!(p.frame(), expected);
                now += p.next_change(now).unwrap().as_secs_f64();
            }
        }
    }

    #[test]
    fn damaged_settings_still_play() {
        let mut p = Player::new(0, [24, 0]);
        p.play(0.0);
        p.update(5.0);
        assert_eq!((p.frame(), p.rate()), (0, 24.0));
    }
}
