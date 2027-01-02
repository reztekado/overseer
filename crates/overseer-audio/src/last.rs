// SPDX-License-Identifier: AGPL-3.0-only

//! The last values of a measurement.

use std::collections::VecDeque;

/// The last values of a measurement.
#[derive(Clone, Debug)]
pub struct Last<T> {
    values: VecDeque<T>,
    capacity: usize,
}

impl<T: Copy> Last<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            values: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Adds a value. If there are too many, this removes the oldest value.
    pub fn push(&mut self, value: T) {
        if self.values.len() == self.capacity {
            self.values.pop_front();
        }
        self.values.push_back(value);
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    /// The values, from the newest one to the oldest one.
    pub fn newest(&self) -> impl Iterator<Item = T> {
        self.values.iter().rev().copied()
    }

    /// The values, from the oldest one to the newest one.
    pub fn oldest(&self) -> impl Iterator<Item = T> + Clone {
        self.values.iter().copied()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn is_full(&self) -> bool {
        self.values.len() == self.capacity
    }
}
