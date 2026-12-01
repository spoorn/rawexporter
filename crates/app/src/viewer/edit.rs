//! Edit mode's model: the look picked and its Amount, the Light and Color sliders, the edit's own
//! history, which Undo and Redo go through while editing, whether the edit has been saved, and
//! whether the original shows in its place. It has no UI code: the panel shows it, and the viewer
//! grades the photo as it says.
//!
//! A slider dragged changes the edit at once, so the photo follows, and the edit's history takes a
//! step once it's let go ([`EditState::commit`]). Picking a look, Previous and Reset are steps of
//! their own.

use imangoe_core::grade::{Edit, Grade, looks};

/// A slider of the edit panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// How strong the look is.
    Amount,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Fade,
    /// Blue to orange.
    Temperature,
    /// Green to magenta.
    Tint,
    Vibrance,
    Saturation,
}

impl Control {
    pub const ALL: [Self; 10] = [
        Self::Amount,
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Fade,
        Self::Temperature,
        Self::Tint,
        Self::Vibrance,
        Self::Saturation,
    ];
    /// The Light section's sliders, in order.
    pub const LIGHT: [Self; 5] = [
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Fade,
    ];
    /// The Color section's sliders, in order.
    pub const COLOR: [Self; 4] = [
        Self::Temperature,
        Self::Tint,
        Self::Vibrance,
        Self::Saturation,
    ];

    pub fn label(self) -> &'static str {
        self.spec().label
    }

    /// The lowest and highest it goes.
    pub fn range(self) -> (f32, f32) {
        let spec = self.spec();
        (spec.min, spec.max)
    }

    /// How far a step of the slider goes.
    pub fn step(self) -> f32 {
        self.spec().step
    }

    /// Where it starts, and goes back to when it's reset: where it changes nothing, or for
    /// Amount, the look as it's made.
    pub fn default_value(self) -> f32 {
        match self {
            Self::Amount => 100.0,
            _ => 0.0,
        }
    }

    /// Its value as the panel shows it: `100%` for Amount, `+0.40` for Exposure, `−15` for the
    /// others, with a minus sign rather than a hyphen.
    pub fn format(self, value: f32) -> String {
        let text = match self {
            Self::Amount => return format!("{value:.0}%"),
            Self::Exposure => format!("{:.2}", value.abs()),
            _ => format!("{:.0}", value.abs()),
        };
        // A value that shows as zero has no sign.
        if text.bytes().all(|byte| byte == b'0' || byte == b'.') {
            text
        } else if value < 0.0 {
            format!("−{text}")
        } else {
            format!("+{text}")
        }
    }

    fn spec(self) -> Spec {
        let spec = |label, min, max, step, undo, redo| Spec {
            label,
            min,
            max,
            step,
            undo,
            redo,
        };
        let both = |label, undo, redo| spec(label, -100.0, 100.0, 1.0, undo, redo);
        match self {
            Self::Amount => spec("Amount", 0.0, 150.0, 1.0, "Undo Amount", "Redo Amount"),
            Self::Exposure => spec(
                "Exposure",
                -3.0,
                3.0,
                0.05,
                "Undo Exposure",
                "Redo Exposure",
            ),
            Self::Contrast => both("Contrast", "Undo Contrast", "Redo Contrast"),
            Self::Highlights => both("Highlights", "Undo Highlights", "Redo Highlights"),
            Self::Shadows => both("Shadows", "Undo Shadows", "Redo Shadows"),
            Self::Fade => spec("Fade", 0.0, 100.0, 1.0, "Undo Fade", "Redo Fade"),
            Self::Temperature => both("Temperature", "Undo Temperature", "Redo Temperature"),
            Self::Tint => both("Tint", "Undo Tint", "Redo Tint"),
            Self::Vibrance => both("Vibrance", "Undo Vibrance", "Redo Vibrance"),
            Self::Saturation => both("Saturation", "Undo Saturation", "Redo Saturation"),
        }
    }
}

/// What a control is: its label, its range and step, and its Edit menu items.
struct Spec {
    label: &'static str,
    min: f32,
    max: f32,
    step: f32,
    undo: &'static str,
    redo: &'static str,
}

/// Everything the panel says: the look picked, its Amount, and the panel's own sliders. A step of
/// the edit's history.
#[derive(Debug, Clone, PartialEq)]
pub struct Adjustments {
    /// The built-in look picked, by its place among [`looks`].
    pub look: Option<usize>,
    /// How strong the look is, in percent: 100 as it's made, from 0 to 150.
    pub amount: f32,
    /// The Light and Color sliders.
    pub grade: Grade,
}

impl Default for Adjustments {
    fn default() -> Self {
        Self {
            look: None,
            amount: Control::Amount.default_value(),
            grade: Grade::default(),
        }
    }
}

impl Adjustments {
    /// The edit to grade the photo with.
    pub fn edit(&self) -> Edit {
        Edit {
            look: self
                .look
                .and_then(|look| looks().get(look))
                .map(|look| look.grade.clone()),
            amount: self.amount / 100.0,
            settings: self.grade.clone(),
        }
    }

    /// Whether it changes anything: a look at more than 0%, or a slider moved.
    pub fn changes_anything(&self) -> bool {
        (self.look.is_some() && self.amount > 0.0) || self.grade != Grade::default()
    }

    pub fn value(&self, control: Control) -> f32 {
        match control {
            Control::Amount => self.amount,
            Control::Exposure => self.grade.exposure,
            Control::Contrast => self.grade.contrast,
            Control::Highlights => self.grade.highlights,
            Control::Shadows => self.grade.shadows,
            Control::Fade => self.grade.fade,
            Control::Temperature => self.grade.temperature,
            Control::Tint => self.grade.tint,
            Control::Vibrance => self.grade.vibrance,
            Control::Saturation => self.grade.saturation,
        }
    }

    fn slot(&mut self, control: Control) -> &mut f32 {
        match control {
            Control::Amount => &mut self.amount,
            Control::Exposure => &mut self.grade.exposure,
            Control::Contrast => &mut self.grade.contrast,
            Control::Highlights => &mut self.grade.highlights,
            Control::Shadows => &mut self.grade.shadows,
            Control::Fade => &mut self.grade.fade,
            Control::Temperature => &mut self.grade.temperature,
            Control::Tint => &mut self.grade.tint,
            Control::Vibrance => &mut self.grade.vibrance,
            Control::Saturation => &mut self.grade.saturation,
        }
    }
}

/// What a step of the history changed, for the Edit menu's Undo and Redo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Changed {
    Look,
    Control(Control),
    /// Reset put everything back where it changes nothing.
    Reset,
    /// Several sliders at once, as Previous moves them.
    Several,
}

impl Changed {
    /// What changed from `before` to `after`: the look, if it's another, or the slider moved.
    fn between(before: &Adjustments, after: &Adjustments) -> Self {
        if before.look != after.look {
            return Self::Look;
        }
        let mut moved = Control::ALL
            .into_iter()
            .filter(|&control| before.value(control) != after.value(control));
        match (moved.next(), moved.next()) {
            (Some(control), None) => Self::Control(control),
            _ => Self::Several,
        }
    }

    fn undo_label(self) -> &'static str {
        match self {
            Self::Look => "Undo Look",
            Self::Control(control) => control.spec().undo,
            Self::Reset => "Undo Reset",
            Self::Several => "Undo Edit",
        }
    }

    fn redo_label(self) -> &'static str {
        match self {
            Self::Look => "Redo Look",
            Self::Control(control) => control.spec().redo,
            Self::Reset => "Redo Reset",
            Self::Several => "Redo Edit",
        }
    }
}

/// A step of the edit's history: the edit as it was then, and what made it so.
#[derive(Debug, Clone)]
struct Step {
    adjustments: Adjustments,
    made_by: Changed,
}

/// An edit under way.
#[derive(Debug, Clone)]
pub struct EditState {
    /// As the panel shows it, a slider being dragged included.
    now: Adjustments,
    /// The steps Undo and Redo go through, the first as editing began.
    history: Vec<Step>,
    /// The step of `history` the edit was last committed at.
    at: usize,
    /// What was last saved as a JPEG, if anything was.
    saved: Option<Adjustments>,
    /// The original shows in place of the edit.
    original: bool,
    /// Goes up at every change, so a picture graded for an older edit can be told from one
    /// graded for this one.
    version: u64,
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            now: Adjustments::default(),
            history: vec![Step {
                adjustments: Adjustments::default(),
                made_by: Changed::Several,
            }],
            at: 0,
            saved: None,
            original: false,
            version: 0,
        }
    }
}

impl EditState {
    pub fn adjustments(&self) -> &Adjustments {
        &self.now
    }

    /// The edit to grade the photo with.
    pub fn edit(&self) -> Edit {
        self.now.edit()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn changes_anything(&self) -> bool {
        self.now.changes_anything()
    }

    pub fn value(&self, control: Control) -> f32 {
        self.now.value(control)
    }

    pub fn look(&self) -> Option<usize> {
        self.now.look
    }

    /// Moves a slider to `value`, as a drag does, on its step and within its range. Undo goes
    /// back to before it once it's committed. Says whether anything changed.
    pub fn set(&mut self, control: Control, value: f32) -> bool {
        let (min, max) = control.range();
        let step = control.step();
        // On the slider's steps counted from zero, so a value is the same however it was come to.
        let value = ((value.clamp(min, max) / step).round() * step).clamp(min, max);
        let value = if value == 0.0 { 0.0 } else { value };
        let slot = self.now.slot(control);
        if *slot == value {
            return false;
        }
        *slot = value;
        self.version += 1;
        true
    }

    /// Whether the edit is as the step it's at says, with nothing moved since.
    fn committed(&self) -> bool {
        self.history[self.at].adjustments == self.now
    }

    /// Makes the edit as it is now a step of its history, unless it's the step it's at already.
    /// What was undone can't be redone after it. Says whether it took a step.
    pub fn commit(&mut self) -> bool {
        let made_by = Changed::between(&self.history[self.at].adjustments, &self.now);
        self.push(made_by)
    }

    fn push(&mut self, made_by: Changed) -> bool {
        if self.committed() {
            return false;
        }
        self.history.truncate(self.at + 1);
        self.history.push(Step {
            adjustments: self.now.clone(),
            made_by,
        });
        self.at += 1;
        true
    }

    /// Picks a built-in look, by its place among [`looks`], or none, with Amount at 100%. The
    /// sliders stay. Picking the look picked already changes nothing. A step of its own.
    pub fn pick_look(&mut self, look: Option<usize>) {
        if look == self.now.look {
            return;
        }
        self.commit();
        self.now.look = look;
        self.now.amount = Control::Amount.default_value();
        self.version += 1;
        self.push(Changed::Look);
    }

    /// Takes `adjustments` whole, as Previous does. A step of its own.
    pub fn apply(&mut self, adjustments: &Adjustments) {
        self.commit();
        if self.now != *adjustments {
            self.now = adjustments.clone();
            self.version += 1;
            self.commit();
        }
    }

    /// Back to the photo as it is: no look, and every slider where it changes nothing. A step of
    /// its own.
    pub fn reset(&mut self) {
        self.commit();
        if self.now != Adjustments::default() {
            self.now = Adjustments::default();
            self.version += 1;
            self.push(Changed::Reset);
        }
    }

    pub fn can_redo(&self) -> bool {
        self.at + 1 < self.history.len() && self.committed()
    }

    /// Goes back a step. A change not yet committed is a step too. Says whether it went.
    pub fn undo(&mut self) -> bool {
        self.commit();
        if self.at == 0 {
            return false;
        }
        self.at -= 1;
        self.now = self.history[self.at].adjustments.clone();
        self.version += 1;
        true
    }

    /// Goes forward a step that was undone. Says whether it went.
    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        self.at += 1;
        self.now = self.history[self.at].adjustments.clone();
        self.version += 1;
        true
    }

    /// What Undo would take back, as its menu item says, such as `Undo Exposure`.
    pub fn undo_label(&self) -> Option<&'static str> {
        if !self.committed() {
            let before = &self.history[self.at].adjustments;
            return Some(Changed::between(before, &self.now).undo_label());
        }
        (self.at > 0).then(|| self.history[self.at].made_by.undo_label())
    }

    /// What Redo would do again, as `Redo Exposure`.
    pub fn redo_label(&self) -> Option<&'static str> {
        if !self.can_redo() {
            return None;
        }
        Some(self.history[self.at + 1].made_by.redo_label())
    }

    /// `adjustments`, the edit as it was, is being saved as a JPEG.
    pub fn mark_saved(&mut self, adjustments: &Adjustments) {
        self.saved = Some(adjustments.clone());
    }

    /// Whether the edit changes the photo in a way that hasn't been saved: leaving would lose it.
    pub fn is_unsaved(&self) -> bool {
        self.changes_anything() && self.saved.as_ref() != Some(&self.now)
    }

    /// Whether the original shows in place of the edit.
    pub fn shows_original(&self) -> bool {
        self.original
    }

    pub fn toggle_original(&mut self) {
        self.original = !self.original;
    }
}

#[cfg(test)]
mod tests {
    use imangoe_core::grade::GROUPS;

    use super::*;

    /// The place of the built-in look called `name`.
    fn look(name: &str) -> usize {
        looks()
            .iter()
            .position(|look| look.name == name)
            .unwrap_or_else(|| panic!("no look called {name}"))
    }

    #[test]
    fn starts_with_nothing_changed_and_nothing_to_undo() {
        let state = EditState::default();

        assert!(!state.changes_anything());
        assert!(!state.is_unsaved());
        assert!(!state.can_redo());
        assert_eq!(state.undo_label(), None);
        assert_eq!(
            state.edit(),
            Edit {
                amount: 1.0,
                ..Edit::default()
            }
        );
        assert_eq!(state.value(Control::Amount), 100.0);
    }

    #[test]
    fn a_look_applies_at_its_amount_under_the_sliders() {
        let mut state = EditState::default();
        state.set(Control::Exposure, 0.5);
        state.commit();

        state.pick_look(Some(look("Vivid")));
        state.set(Control::Amount, 60.0);

        let edit = state.edit();
        assert_eq!(edit.look.as_ref(), Some(&looks()[look("Vivid")].grade));
        assert!((edit.amount - 0.6).abs() < 1e-6);
        assert_eq!(edit.settings.exposure, 0.5, "the sliders stay");
        assert!(state.changes_anything());

        // At 0% a look changes nothing.
        state.set(Control::Exposure, 0.0);
        state.set(Control::Amount, 0.0);
        assert!(!state.changes_anything());
    }

    #[test]
    fn picking_a_look_sets_amount_to_100_and_keeps_the_sliders() {
        let mut state = EditState::default();
        state.pick_look(Some(look("Moody")));
        state.set(Control::Amount, 40.0);
        state.set(Control::Contrast, 12.0);
        state.commit();

        state.pick_look(Some(look("Mono")));

        assert_eq!(state.look(), Some(look("Mono")));
        assert_eq!(state.value(Control::Amount), 100.0);
        assert_eq!(state.value(Control::Contrast), 12.0);
        // The same look again keeps its Amount.
        state.set(Control::Amount, 70.0);
        state.commit();
        state.pick_look(Some(look("Mono")));
        assert_eq!(state.value(Control::Amount), 70.0);
        assert_eq!(state.undo_label(), Some("Undo Amount"));
    }

    #[test]
    fn sliders_keep_to_their_steps_and_ranges() {
        let mut state = EditState::default();

        assert!(state.set(Control::Exposure, 0.4013));
        assert_eq!(state.value(Control::Exposure), 0.4);
        assert!(!state.set(Control::Exposure, 0.399), "the same step");
        state.set(Control::Contrast, 250.0);
        assert_eq!(state.value(Control::Contrast), 100.0);
        state.set(Control::Fade, -10.0);
        assert_eq!(state.value(Control::Fade), 0.0);
        state.set(Control::Amount, 151.0);
        assert_eq!(state.value(Control::Amount), 150.0);
        // Back to the start by another way, it's zero exactly.
        state.set(Control::Exposure, -0.0001);
        assert_eq!(state.value(Control::Exposure).to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_drag_is_one_step_once_let_go() {
        let mut state = EditState::default();
        let version = state.version();

        for value in [5.0, 10.0, 15.0] {
            assert!(state.set(Control::Contrast, value));
        }
        assert!(state.version() > version, "the photo follows the drag");
        assert!(state.commit());
        assert!(!state.commit(), "nothing new");

        assert_eq!(state.undo_label(), Some("Undo Contrast"));
        assert!(state.undo());
        assert_eq!(state.value(Control::Contrast), 0.0);
        assert!(!state.undo());
        assert_eq!(state.redo_label(), Some("Redo Contrast"));
        assert!(state.redo());
        assert_eq!(state.value(Control::Contrast), 15.0);
        assert!(!state.redo());
    }

    #[test]
    fn a_change_not_yet_committed_is_undone_too() {
        let mut state = EditState::default();
        state.set(Control::Shadows, 30.0);

        assert_eq!(state.undo_label(), Some("Undo Shadows"));
        assert!(state.undo());

        assert_eq!(state.value(Control::Shadows), 0.0);
        assert!(state.redo());
        assert_eq!(state.value(Control::Shadows), 30.0);
    }

    #[test]
    fn a_new_change_ends_what_can_be_redone() {
        let mut state = EditState::default();
        state.set(Control::Tint, 20.0);
        state.commit();
        state.set(Control::Tint, 40.0);
        state.commit();
        state.undo();

        state.set(Control::Vibrance, 25.0);
        state.commit();

        assert!(!state.can_redo());
        assert_eq!(state.redo_label(), None);
        state.undo();
        assert_eq!(state.value(Control::Tint), 20.0);
        assert_eq!(state.value(Control::Vibrance), 0.0);
    }

    #[test]
    fn names_what_each_step_changed() {
        let mut state = EditState::default();
        state.pick_look(Some(look("Warm")));
        assert_eq!(state.undo_label(), Some("Undo Look"));

        state.reset();
        assert_eq!(state.undo_label(), Some("Undo Reset"));
        assert!(!state.changes_anything());

        let previous = Adjustments {
            look: Some(look("Teal & Orange")),
            amount: 80.0,
            grade: Grade {
                exposure: -0.3,
                ..Grade::default()
            },
        };
        state.apply(&previous);
        assert_eq!(state.undo_label(), Some("Undo Look"));
        state.undo();
        assert_eq!(state.redo_label(), Some("Redo Look"));
        state.redo();

        let mut several = previous.clone();
        several.grade.exposure = 0.2;
        several.grade.tint = 10.0;
        state.apply(&several);
        assert_eq!(state.undo_label(), Some("Undo Edit"));

        // A slider moved back to where it changes nothing is that slider, not a reset.
        let mut state = EditState::default();
        state.set(Control::Saturation, -40.0);
        state.commit();
        state.set(Control::Saturation, 0.0);
        state.commit();
        assert_eq!(state.undo_label(), Some("Undo Saturation"));
    }

    #[test]
    fn reset_clears_everything_as_a_step_of_its_own() {
        let mut state = EditState::default();
        state.pick_look(Some(look("Sepia")));
        state.set(Control::Exposure, 1.0);
        state.commit();

        state.reset();

        assert_eq!(state.adjustments(), &Adjustments::default());
        assert!(state.undo());
        assert_eq!(state.look(), Some(look("Sepia")));
        assert_eq!(state.value(Control::Exposure), 1.0);
    }

    #[test]
    fn an_edit_is_unsaved_until_saved_as_it_is() {
        let mut state = EditState::default();
        state.set(Control::Temperature, 30.0);
        state.commit();
        assert!(state.is_unsaved());

        let now = state.adjustments().clone();
        state.mark_saved(&now);
        assert!(!state.is_unsaved());

        state.set(Control::Temperature, 35.0);
        assert!(state.is_unsaved());
        state.undo();
        assert!(!state.is_unsaved(), "back to what was saved");
        // Nothing changed, nothing to lose.
        state.reset();
        assert!(!state.is_unsaved());
    }

    #[test]
    fn the_original_shows_without_changing_the_edit() {
        let mut state = EditState::default();
        state.set(Control::Contrast, 20.0);
        let version = state.version();

        state.toggle_original();

        assert!(state.shows_original());
        assert_eq!(state.version(), version);
        assert!(!state.can_redo());
        state.toggle_original();
        assert!(!state.shows_original());
    }

    #[test]
    fn says_each_value_as_the_panel_shows_it() {
        assert_eq!(Control::Amount.format(100.0), "100%");
        assert_eq!(Control::Exposure.format(0.4), "+0.40");
        assert_eq!(Control::Exposure.format(-1.25), "−1.25");
        assert_eq!(Control::Exposure.format(0.0), "0.00");
        assert_eq!(Control::Exposure.format(-0.001), "0.00");
        assert_eq!(Control::Contrast.format(15.0), "+15");
        assert_eq!(Control::Contrast.format(-15.0), "−15");
        assert_eq!(Control::Contrast.format(0.0), "0");
        assert_eq!(Control::Fade.format(8.0), "+8");
    }

    #[test]
    fn every_look_has_a_place_in_a_group() {
        assert!(looks().iter().all(|look| GROUPS.contains(&look.group)));
    }
}
