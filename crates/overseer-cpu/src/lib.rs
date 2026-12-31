// SPDX-License-Identifier: AGPL-3.0-only

//! Selects the best processor instructions when the program starts.
//!
//! This is the only crate, other than the `-sys` crates, that can contain
//! unsafe code. The code for the measurements must not be here.
//!
//! All the versions do the same operations with the same results. Only the
//! width of the instructions is different.
//!
//! On ARM, the target processors have the same vector instructions, so there is
//! only one version.

/// A calculation that is faster with better instructions.
pub trait Kernel {
    /// The result of the calculation.
    type Output;

    /// Does the calculation. Write `#[inline(always)]` before this function,
    /// and before each function that it calls in its loops. If not, the
    /// compiler does not use the better instructions there.
    fn run(self) -> Self::Output;
}

/// Some instructions that this processor has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instructions(Set);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    /// The instructions that each target processor has.
    Base,
    /// Private, so that only `available` can make it, after a check.
    #[cfg(target_arch = "x86_64")]
    Avx2,
}

impl Instructions {
    /// The best instructions of this processor.
    #[must_use]
    pub fn best() -> Self {
        Self::available().last().unwrap_or(Self(Set::Base))
    }

    /// All the instructions of this processor that overseer can use, from slow
    /// to fast. The tests compare their results.
    pub fn available() -> impl Iterator<Item = Self> {
        let base = std::iter::once(Self(Set::Base));
        #[cfg(target_arch = "x86_64")]
        let base = base.chain(is_x86_feature_detected!("avx2").then_some(Self(Set::Avx2)));
        base
    }

    /// Does a calculation with these instructions.
    #[inline]
    pub fn run<K: Kernel>(self, kernel: K) -> K::Output {
        match self.0 {
            Set::Base => kernel.run(),
            #[cfg(target_arch = "x86_64")]
            #[expect(unsafe_code)]
            // SAFETY: `available` makes this value only if the processor has AVX2.
            Set::Avx2 => unsafe { avx2(kernel) },
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn avx2<K: Kernel>(kernel: K) -> K::Output {
    kernel.run()
}

#[cfg(test)]
mod tests {
    use super::{Instructions, Kernel};

    struct Sum<'a>(&'a [u32]);

    impl Kernel for Sum<'_> {
        type Output = u32;

        #[inline(always)]
        fn run(self) -> u32 {
            self.0.iter().sum()
        }
    }

    #[test]
    fn all_instructions_give_the_same_result() {
        let values: Vec<u32> = (0..1000).collect();
        assert!(Instructions::available().any(|x| x == Instructions::best()));
        for instructions in Instructions::available() {
            assert_eq!(instructions.run(Sum(&values)), 499_500);
        }
    }
}
