//! Ion's own characters: the letter "i" come to life. A body with a face, and
//! the dot of the "i" floating over it. The dot tells how it is doing: it
//! swings while working, jumps when it needs you, rests on the head when idle
//! for long, and has fallen to the ground when something went wrong.
//!
//! A character is its own view and only wakes for its next pose, so a resting
//! one costs a frame every few seconds, and none at all while the window is in
//! the background or motion is reduced.
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Corners, ElementId, Hsla, IntoElement, ParentElement, Render,
    RenderOnce, Styled, Window, canvas, div, fill, hsla, point, px, rgb, size,
};

use crate::model::{ProviderKind, SessionStatus};
use crate::theme::Theme;

/// How a character feels, which is how its work is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mood {
    Resting,
    Working,
    /// Raises an arm: it needs an answer from you.
    Waiting,
    Happy,
    Stuck,
    Asleep,
}
impl Mood {
    #[cfg(any(test, debug_assertions))]
    pub const ALL: [Self; 6] = [
        Self::Resting,
        Self::Working,
        Self::Waiting,
        Self::Happy,
        Self::Stuck,
        Self::Asleep,
    ];
    pub fn of(status: SessionStatus) -> Self {
        match status {
            SessionStatus::Connecting | SessionStatus::Working => Self::Working,
            SessionStatus::Waiting => Self::Waiting,
            SessionStatus::Failed => Self::Stuck,
            SessionStatus::Background => Self::Asleep,
            SessionStatus::Idle => Self::Resting,
        }
    }
    /// The poses it goes through, each with how long it is held in
    /// milliseconds. The first one is what reduced motion shows.
    fn poses(self) -> &'static [(Pose, u64)] {
        match self {
            Self::Resting => {
                const {
                    &[
                        (Pose::at(Eyes::Open), 3_400),
                        (Pose::at(Eyes::Shut), 130),
                        (Pose::at(Eyes::Open), 2_000),
                        (Pose::at(Eyes::Open).look(-1), 900),
                        (Pose::at(Eyes::Open).look(1), 900),
                    ]
                }
            }
            Self::Working => {
                const {
                    &[
                        (Pose::at(Eyes::Open).look(1).dot(10, -2), 150),
                        (Pose::at(Eyes::Open).look(1).dot(16, 0).step(1), 150),
                        (Pose::at(Eyes::Open).look(1).dot(10, -2), 150),
                        (Pose::at(Eyes::Open).dot(0, -4).lift(1), 150),
                        (Pose::at(Eyes::Open).look(-1).dot(-10, -2), 150),
                        (Pose::at(Eyes::Open).look(-1).dot(-16, 0).step(2), 150),
                        (Pose::at(Eyes::Open).look(-1).dot(-10, -2), 150),
                        (Pose::at(Eyes::Open).dot(0, -4).lift(1), 150),
                    ]
                }
            }
            Self::Waiting => {
                const {
                    &[
                        (Pose::at(Eyes::Wide).dot(0, -6).arm(2), 280),
                        (Pose::at(Eyes::Wide).dot(0, 0).arm(1), 280),
                        (Pose::at(Eyes::Wide).dot(0, -6).arm(2), 280),
                        (Pose::at(Eyes::Wide).dot(0, 0).arm(1), 900),
                    ]
                }
            }
            Self::Happy => {
                const {
                    &[
                        (Pose::at(Eyes::Glad), 1_500),
                        (Pose::at(Eyes::Glad).dot(0, -5).lift(3), 160),
                        (Pose::at(Eyes::Glad).dot(0, -2), 160),
                        (Pose::at(Eyes::Glad).dot(0, -5).lift(3), 160),
                    ]
                }
            }
            Self::Stuck => const { &[(Pose::at(Eyes::Flat).fallen(), u64::MAX)] },
            Self::Asleep => {
                const {
                    &[
                        (Pose::at(Eyes::Shut).dot(0, 8), 1_500),
                        (Pose::at(Eyes::Shut).dot(0, 5), 1_500),
                    ]
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Eyes {
    Open,
    Wide,
    Shut,
    /// Arched, as when laughing.
    Glad,
    /// Two flat lines, low on the face.
    Flat,
}
/// Distances are hundredths of the character's size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Pose {
    eyes: Eyes,
    look: i8,
    dot: (i8, i8),
    lift: i8,
    /// Which feet are up: none, the outer ones or the middle one.
    step: u8,
    /// How high the arm is: none, half or all the way.
    arm: u8,
    fallen: bool,
}
impl Pose {
    const fn at(eyes: Eyes) -> Self {
        Self {
            eyes,
            look: 0,
            dot: (0, 0),
            lift: 0,
            step: 0,
            arm: 0,
            fallen: false,
        }
    }
    const fn look(mut self, side: i8) -> Self {
        self.look = side;
        self
    }
    const fn dot(mut self, x: i8, y: i8) -> Self {
        self.dot = (x, y);
        self
    }
    const fn lift(mut self, up: i8) -> Self {
        self.lift = up;
        self
    }
    const fn step(mut self, feet: u8) -> Self {
        self.step = feet;
        self
    }
    const fn arm(mut self, height: u8) -> Self {
        self.arm = height;
        self
    }
    const fn fallen(mut self) -> Self {
        self.fallen = true;
        self
    }
}

/// The bodies. All are an "i"; what differs is its build and colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Shape {
    Pill,
    Block,
    Arch,
    Drop,
    Bean,
    Bell,
}
impl Shape {
    pub const ALL: [Self; 6] = [
        Self::Pill,
        Self::Block,
        Self::Arch,
        Self::Drop,
        Self::Bean,
        Self::Bell,
    ];
    /// A harness keeps the same character everywhere.
    pub fn of(provider: ProviderKind) -> Self {
        match provider {
            ProviderKind::Claude => Self::Bell,
            ProviderKind::Codex => Self::Block,
            ProviderKind::OpenCode => Self::Pill,
            ProviderKind::DeepSeek => Self::Drop,
            ProviderKind::Cursor => Self::Arch,
            other => Self::ALL[other as usize % Self::ALL.len()],
        }
    }
    fn color(self) -> Hsla {
        match self {
            Self::Pill => rgb(0x6F8CF5),
            Self::Block => rgb(0x3FB6A8),
            Self::Arch => rgb(0xB58AF0),
            Self::Drop => rgb(0x4AA8E0),
            Self::Bean => rgb(0xE98BB0),
            Self::Bell => rgb(0xE8B04A),
        }
        .into()
    }
    /// Width, and the radius of the top and the bottom corners.
    fn build(self) -> (f32, f32, f32) {
        match self {
            Self::Pill => (0.44, 0.22, 0.22),
            Self::Block => (0.52, 0.11, 0.11),
            Self::Arch => (0.50, 0.25, 0.07),
            Self::Drop => (0.52, 0.16, 0.26),
            Self::Bean => (0.60, 0.24, 0.24),
            Self::Bell => (0.56, 0.28, 0.12),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ink {
    Body,
    Shade,
    Face,
    Dot,
}
/// A rounded box in the unit square: left, top, width, height, top and bottom
/// corner radius.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    ink: Ink,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    top: f32,
    bottom: f32,
}

const BODY_TOP: f32 = 0.33;
const GROUND: f32 = 0.95;
const DOT: f32 = 0.20;
const FOOT: f32 = 0.06;

/// The character in one pose, back to front.
fn draw(shape: Shape, pose: Pose) -> Vec<Part> {
    let (width, top, bottom) = shape.build();
    let unit = |hundredths: i8| f32::from(hundredths) / 100.0;
    let body_top = BODY_TOP - unit(pose.lift);
    let height = GROUND - FOOT - BODY_TOP;
    let left = 0.5 - width / 2.0;
    let round = |ink, x, y, w: f32, h: f32| Part {
        ink,
        x,
        y,
        w,
        h,
        top: w.min(h) / 2.0,
        bottom: w.min(h) / 2.0,
    };
    let mut parts = Vec::new();
    if pose.arm > 0 {
        // Behind the body, so it grows out of the shoulder.
        let reach = if pose.arm == 2 { 0.26 } else { 0.18 };
        parts.push(round(
            Ink::Shade,
            0.5 + width / 2.0 - 0.03,
            body_top + 0.30 - reach,
            0.10,
            reach,
        ));
    }
    // The logo's zigzag hem, as three feet that step in turn.
    let foot = width / 4.2;
    for (index, center) in [-1.0, 0.0, 1.0].into_iter().enumerate() {
        let up = if pose.step > 0 && (index + usize::from(pose.step)) % 2 == 0 {
            0.035
        } else {
            0.0
        };
        parts.push(round(
            Ink::Shade,
            0.5 + center * (width / 3.0 - 0.01) - foot / 2.0,
            GROUND - FOOT * 2.0 - unit(pose.lift) - up,
            foot,
            FOOT * 2.0,
        ));
    }
    parts.push(Part {
        ink: Ink::Body,
        x: left,
        y: body_top,
        w: width,
        h: height,
        top,
        bottom,
    });
    let eye_y = body_top + 0.18;
    for side in [-1.0, 1.0] {
        let center = 0.5 + side * 0.10 + f32::from(pose.look) * 0.035;
        let (w, h, down) = match pose.eyes {
            Eyes::Open => (0.075, 0.15, 0.0),
            Eyes::Wide => (0.09, 0.17, -0.02),
            Eyes::Shut => (0.10, 0.035, 0.08),
            Eyes::Glad => (0.10, 0.075, 0.03),
            Eyes::Flat => (0.10, 0.035, 0.13),
        };
        let mut eye = round(Ink::Face, center - w / 2.0, eye_y + down, w, h);
        if pose.eyes == Eyes::Glad {
            (eye.top, eye.bottom) = (0.05, 0.0);
        }
        parts.push(eye);
    }
    parts.push(if pose.fallen {
        round(Ink::Dot, 0.80, GROUND - DOT, DOT, DOT)
    } else {
        let x = 0.5 - DOT / 2.0 + unit(pose.dot.0);
        let y = 0.09 + unit(pose.dot.1) - unit(pose.lift);
        round(Ink::Dot, x, y.max(0.0), DOT, DOT)
    });
    parts
}

/// The pose after `elapsed`, and how long until the next one.
fn pose_at(mood: Mood, elapsed: u64) -> (Pose, Option<u64>) {
    let poses = mood.poses();
    if let [(pose, _)] = poses {
        return (*pose, None);
    }
    let mut at = elapsed % poses.iter().map(|(_, hold)| hold).sum::<u64>();
    for (pose, hold) in poses {
        if at < *hold {
            return (*pose, Some(hold - at));
        }
        at -= hold;
    }
    (poses[0].0, Some(poses[0].1))
}

struct MascotView {
    shape: Shape,
    mood: Mood,
    size: f32,
    since: Instant,
    waking: bool,
}
impl Render for MascotView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let still = cx.reduce_motion() || !window.is_window_active();
        let elapsed = if still {
            0
        } else {
            self.since.elapsed().as_millis() as u64
        };
        let (pose, next) = pose_at(self.mood, elapsed);
        if let Some(next) = next.filter(|_| !still && !self.waking) {
            self.waking = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(next.max(16)))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.waking = false;
                    cx.notify();
                });
            })
            .detach();
        }
        let theme = Theme::current(cx);
        let body = self.shape.color();
        let ink = move |ink: Ink| match ink {
            Ink::Body => body,
            Ink::Shade => body.blend(hsla(0.0, 0.0, 0.0, 0.18)),
            Ink::Face => hsla(0.0, 0.0, 0.07, 1.0),
            Ink::Dot => theme.accent,
        };
        let parts = draw(self.shape, pose);
        div().flex_none().size(px(self.size)).child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let unit = bounds.size.width;
                    for part in &parts {
                        let (top, bottom) = (unit * part.top, unit * part.bottom);
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    bounds.origin + point(unit * part.x, unit * part.y),
                                    size(unit * part.w, unit * part.h),
                                ),
                                ink(part.ink),
                            )
                            .corner_radii(Corners {
                                top_left: top,
                                top_right: top,
                                bottom_left: bottom,
                                bottom_right: bottom,
                            }),
                        );
                    }
                },
            )
            .size_full(),
        )
    }
}

/// A character of `size` pixels. The id keeps its rhythm between frames.
#[derive(gpui::IntoElement)]
pub struct Mascot {
    id: ElementId,
    shape: Shape,
    mood: Mood,
    size: f32,
}
impl Mascot {
    pub fn new(id: impl Into<ElementId>, shape: Shape, mood: Mood, size: f32) -> Self {
        Self {
            id: id.into(),
            shape,
            mood,
            size,
        }
    }
}
impl RenderOnce for Mascot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            shape,
            mood,
            size,
        } = self;
        let view: gpui::Entity<MascotView> = window.use_keyed_state(id, cx, |_, _| MascotView {
            shape,
            mood,
            size,
            since: Instant::now(),
            waking: false,
        });
        view.update(cx, |view, _| {
            if view.mood != mood {
                view.since = Instant::now();
            }
            (view.shape, view.mood, view.size) = (shape, mood, size);
        });
        view.into_any_element() as AnyElement
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_stays_in_its_frame_and_shows_each_mood_differently() {
        for shape in Shape::ALL {
            let mut first_looks: Vec<Vec<Part>> = Vec::new();
            for mood in Mood::ALL {
                for (pose, _) in mood.poses() {
                    let parts = draw(shape, *pose);
                    assert_eq!(parts.iter().filter(|p| p.ink == Ink::Face).count(), 2);
                    assert_eq!(parts.iter().filter(|p| p.ink == Ink::Dot).count(), 1);
                    for part in parts {
                        assert!(
                            part.x >= 0.0
                                && part.y >= 0.0
                                && part.x + part.w <= 1.001
                                && part.y + part.h <= 1.001,
                            "{shape:?} {mood:?}: {part:?}"
                        );
                    }
                }
                // Reduced motion shows only this one, so it has to be enough.
                let look = draw(shape, mood.poses()[0].0);
                assert!(!first_looks.contains(&look), "{shape:?} {mood:?}");
                first_looks.push(look);
            }
        }
        let mut builds = Shape::ALL
            .map(|shape| draw(shape, Mood::Resting.poses()[0].0))
            .to_vec();
        builds.dedup();
        assert_eq!(builds.len(), Shape::ALL.len());
    }

    #[test]
    fn poses_follow_each_other_and_only_wake_when_something_changes() {
        let (open, next) = pose_at(Mood::Resting, 0);
        assert_eq!((open.eyes, next), (Eyes::Open, Some(3_400)));
        assert_eq!(pose_at(Mood::Resting, 3_400).0.eyes, Eyes::Shut);
        assert_eq!(pose_at(Mood::Resting, 3_500).1, Some(30));
        let cycle: u64 = Mood::Resting.poses().iter().map(|(_, hold)| hold).sum();
        assert_eq!(pose_at(Mood::Resting, cycle), pose_at(Mood::Resting, 0));
        // A fallen dot stays where it fell.
        assert_eq!(pose_at(Mood::Stuck, 9_999).1, None);
    }
}
