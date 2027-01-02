// SPDX-License-Identifier: AGPL-3.0-only

//! A filter of the second order.

/// The values of a filter, in the sequence b0, b1, b2, a1, a2.
pub type Values = [f64; 5];

/// One filter stage of the second order.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    pub values: Values,
    state: [f64; 2],
}

impl Biquad {
    pub fn new(values: Values) -> Self {
        Self {
            values,
            state: [0.0; 2],
        }
    }

    #[inline(always)]
    pub fn next(&mut self, x: f64) -> f64 {
        let [b0, b1, b2, a1, a2] = self.values;
        let y = b0 * x + self.state[0];
        self.state[0] = b1 * x - a1 * y + self.state[1];
        self.state[1] = b2 * x - a2 * y;
        y
    }

    /// In silence, the stored values become smaller and smaller. Some processors
    /// calculate very slowly with values near the smallest possible number.
    pub fn remove_tiny_values(&mut self) {
        for state in &mut self.state {
            if state.abs() < 1e-30 {
                *state = 0.0;
            }
        }
    }

    /// Removes the stored samples. The next samples start after silence.
    pub fn restart(&mut self) {
        self.state = [0.0; 2];
    }
}
