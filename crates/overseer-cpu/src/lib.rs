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

    /// Write `false` if the base version is not slower than the AVX version.
    /// This is usual for whole numbers: AVX has wider instructions only for
    /// floating-point numbers, and AVX2 has them for all.
    const AVX: bool = true;

    /// Write `true` if a measurement shows that the AVX-512 version is faster
    /// than the AVX2 version. If not, the AVX2 version also operates on the
    /// processors with AVX-512.
    const AVX512: bool = false;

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
    // Only `available` makes the other values, after a check.
    #[cfg(target_arch = "x86_64")]
    Avx,
    #[cfg(target_arch = "x86_64")]
    Avx2,
    #[cfg(target_arch = "x86_64")]
    Avx512,
}

impl Instructions {
    /// The best instructions of this processor.
    #[must_use]
    pub fn best() -> Self {
        Self::available().last().unwrap_or(Self(Set::Base))
    }

    /// The name for a report or a log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self.0 {
            Set::Base if cfg!(target_arch = "x86_64") => "SSE2",
            Set::Base => "base",
            #[cfg(target_arch = "x86_64")]
            Set::Avx => "AVX",
            #[cfg(target_arch = "x86_64")]
            Set::Avx2 => "AVX2",
            #[cfg(target_arch = "x86_64")]
            Set::Avx512 => "AVX-512",
        }
    }

    /// All the instructions of this processor that overseer can use, from slow
    /// to fast. The tests compare their results.
    pub fn available() -> impl Iterator<Item = Self> {
        let base = std::iter::once(Self(Set::Base));
        #[cfg(target_arch = "x86_64")]
        let base = base.chain(better().into_iter().flatten().map(Self));
        base
    }

    /// Does a calculation with these instructions.
    #[inline]
    pub fn run<K: Kernel>(self, kernel: K) -> K::Output {
        match self.0 {
            Set::Base => kernel.run(),
            #[cfg(target_arch = "x86_64")]
            #[expect(unsafe_code)]
            // SAFETY: `available` makes this value only if the processor has AVX.
            Set::Avx if K::AVX => unsafe { avx(kernel) },
            #[cfg(target_arch = "x86_64")]
            Set::Avx => kernel.run(),
            #[cfg(target_arch = "x86_64")]
            #[expect(unsafe_code)]
            // SAFETY: `available` makes this value only if the processor has AVX2.
            Set::Avx2 => unsafe { avx2(kernel) },
            #[cfg(target_arch = "x86_64")]
            #[expect(unsafe_code)]
            // SAFETY: `available` makes this value only if the processor has
            // AVX2 and all the AVX-512 parts of the function.
            Set::Avx512 => unsafe {
                if K::AVX512 {
                    avx512(kernel)
                } else {
                    avx2(kernel)
                }
            },
        }
    }
}

/// The instructions that are better than the base, if this processor and the
/// operating system can use them, from slow to fast.
#[cfg(target_arch = "x86_64")]
fn better() -> [Option<Set>; 3] {
    let avx = is_x86_feature_detected!("avx");
    let avx2 = avx && is_x86_feature_detected!("avx2");
    // The code does not use VBMI2. But the processors without it are the first
    // ones with AVX-512 (Skylake-X, Cascade Lake), which decrease their clock
    // frequency for the wide instructions. They use AVX2.
    let avx512 = avx2
        && is_x86_feature_detected!("avx512vbmi2")
        && is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx512bw")
        && is_x86_feature_detected!("avx512dq")
        && is_x86_feature_detected!("avx512vl");
    [
        avx.then_some(Set::Avx),
        avx2.then_some(Set::Avx2),
        avx512.then_some(Set::Avx512),
    ]
}

// Do not enable "fma" in these functions. Its instructions round one time and
// not two times, so the results could be different on each processor.

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
fn avx<K: Kernel>(kernel: K) -> K::Output {
    kernel.run()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn avx2<K: Kernel>(kernel: K) -> K::Output {
    kernel.run()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,avx512bw,avx512dq,avx512vl")]
fn avx512<K: Kernel>(kernel: K) -> K::Output {
    kernel.run()
}

#[cfg(test)]
mod tests {
    use super::{Instructions, Kernel};

    struct Sum<'a, const AVX: bool, const AVX512: bool>(&'a [u32]);

    impl<const AVX: bool, const AVX512: bool> Kernel for Sum<'_, AVX, AVX512> {
        type Output = u32;
        const AVX: bool = AVX;
        const AVX512: bool = AVX512;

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
            assert_eq!(instructions.run(Sum::<false, false>(&values)), 499_500);
            assert_eq!(instructions.run(Sum::<true, true>(&values)), 499_500);
        }
    }
}
