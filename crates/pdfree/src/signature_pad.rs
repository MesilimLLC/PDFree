//! Strokes drawn in the visual-signature pad, with bounded undo and redo.

/// Most strokes one signature may hold.
const MAX_STROKES: usize = 128;
/// Most points across all strokes of one signature.
const MAX_POINTS: usize = 16_384;
/// Smallest pointer movement (Manhattan distance, in pad fractions) that adds a point.
const MIN_STEP: f32 = 0.001;

pub type Stroke = Vec<[f32; 2]>;

#[derive(Default)]
pub struct SignaturePad {
    strokes: Vec<Stroke>,
    redo: Vec<Stroke>,
    /// Strokes removed by Clear, which one Undo brings back.
    cleared: Option<Vec<Stroke>>,
}

impl SignaturePad {
    pub fn strokes(&self) -> &[Stroke] {
        &self.strokes
    }

    pub fn can_undo(&self) -> bool {
        !self.strokes.is_empty() || self.cleared.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Starts a stroke. A new stroke discards anything that could be redone.
    pub fn begin(&mut self, point: [f32; 2]) {
        if self.strokes.len() < MAX_STROKES {
            self.redo.clear();
            self.cleared = None;
            self.strokes.push(vec![point]);
        }
    }

    /// Extends the current stroke while the point and stroke budgets allow it.
    pub fn extend(&mut self, point: [f32; 2]) {
        let points: usize = self.strokes.iter().map(Vec::len).sum();
        if points >= MAX_POINTS {
            return;
        }
        if let Some(line) = self.strokes.last_mut()
            && line.last().is_none_or(|last| {
                (last[0] - point[0]).abs() + (last[1] - point[1]).abs() > MIN_STEP
            })
        {
            line.push(point);
        }
    }

    pub fn undo(&mut self) {
        if let Some(stroke) = self.strokes.pop() {
            self.redo.push(stroke);
        } else if let Some(strokes) = self.cleared.take() {
            self.strokes = strokes;
        }
    }

    pub fn redo(&mut self) {
        if let Some(stroke) = self.redo.pop() {
            self.strokes.push(stroke);
        }
    }

    /// Empties the pad, leaving one Undo that restores everything.
    pub fn clear(&mut self) {
        if !self.strokes.is_empty() {
            self.cleared = Some(std::mem::take(&mut self.strokes));
        }
        self.redo.clear();
    }

    /// Forgets everything, with nothing to undo, for a fresh dialog.
    pub fn reset(&mut self) {
        self.strokes.clear();
        self.redo.clear();
        self.cleared = None;
    }

    pub fn to_vec(&self) -> Vec<Stroke> {
        self.strokes.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(pad: &mut SignaturePad, x: f32) {
        pad.begin([x, 0.5]);
        pad.extend([x + 0.1, 0.5]);
    }

    #[test]
    fn undo_and_redo_move_whole_strokes_in_order() {
        let mut pad = SignaturePad::default();
        assert!(!pad.can_undo() && !pad.can_redo());
        draw(&mut pad, 0.1);
        draw(&mut pad, 0.5);
        assert_eq!(pad.strokes().len(), 2);
        pad.undo();
        assert_eq!(pad.strokes().len(), 1);
        assert!(pad.can_undo() && pad.can_redo());
        pad.redo();
        assert_eq!(pad.strokes().len(), 2);
        assert_eq!(pad.strokes()[1][0], [0.5, 0.5]);
        assert!(!pad.can_redo());
    }

    #[test]
    fn drawing_after_undo_discards_the_redo_stack() {
        let mut pad = SignaturePad::default();
        draw(&mut pad, 0.1);
        draw(&mut pad, 0.4);
        pad.undo();
        assert!(pad.can_redo());
        draw(&mut pad, 0.7);
        assert!(!pad.can_redo());
        pad.redo();
        assert_eq!(pad.strokes().len(), 2);
    }

    #[test]
    fn clear_can_be_undone_once_and_reset_forgets_everything() {
        let mut pad = SignaturePad::default();
        pad.undo();
        pad.redo();
        draw(&mut pad, 0.2);
        draw(&mut pad, 0.6);
        pad.clear();
        assert!(pad.to_vec().is_empty() && !pad.can_redo());
        assert!(pad.can_undo());
        pad.undo();
        assert_eq!(pad.strokes().len(), 2);
        assert!(!pad.can_redo());
        pad.clear();
        draw(&mut pad, 0.3);
        assert_eq!(pad.strokes().len(), 1);
        pad.undo();
        assert!(
            !pad.can_undo(),
            "drawing after Clear drops the restorable strokes"
        );
        draw(&mut pad, 0.4);
        pad.reset();
        assert!(!pad.can_undo() && !pad.can_redo() && pad.to_vec().is_empty());
    }

    #[test]
    fn tiny_movements_are_ignored_and_the_stroke_cap_holds_after_undo() {
        let mut pad = SignaturePad::default();
        pad.begin([0.5, 0.5]);
        pad.extend([0.5005, 0.5]);
        assert_eq!(pad.strokes()[0].len(), 1);
        for _ in 0..MAX_STROKES + 10 {
            pad.begin([0.1, 0.1]);
        }
        assert_eq!(pad.strokes().len(), MAX_STROKES);
        pad.undo();
        pad.begin([0.2, 0.2]);
        assert_eq!(pad.strokes().len(), MAX_STROKES);
    }

    #[test]
    fn point_budget_stops_further_points() {
        let mut pad = SignaturePad::default();
        pad.begin([0.0, 0.0]);
        for i in 1..MAX_POINTS + 50 {
            pad.extend([(i % 1000) as f32 / 1000.0, (i / 1000) as f32 / 100.0 + 0.01]);
        }
        assert!(pad.strokes().iter().map(Vec::len).sum::<usize>() <= MAX_POINTS);
    }
}
