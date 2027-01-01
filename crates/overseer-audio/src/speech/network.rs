// SPDX-License-Identifier: AGPL-3.0-only

//! Reads the trained networks, and calculates their layers.

use overseer_cpu::{Instructions, Kernel};

use super::header::Value;

/// The tensors of a file with the format *safetensors*. All the numbers have
/// 16 bits.
pub struct Tensors<'a> {
    header: Value,
    data: &'a [u8],
}

impl<'a> Tensors<'a> {
    /// `None` if the file is not correct.
    pub fn read(file: &'a [u8]) -> Option<Self> {
        let (len, rest) = file.split_first_chunk::<8>()?;
        let (header, data) = rest.split_at_checked(u64::from_le_bytes(*len).try_into().ok()?)?;
        Some(Self {
            header: Value::read(header)?,
            data,
        })
    }

    /// A text that the converter wrote.
    pub fn detail(&self, name: &str) -> Option<&str> {
        self.header.get("__metadata__")?.get(name)?.text()
    }

    fn numbers(&self, name: &str) -> Option<Vec<f32>> {
        let tensor = self.header.get(name)?;
        let [start, end] = tensor.get("data_offsets")?.pair()?;
        let (numbers, rest) = self.data.get(start..end)?.as_chunks::<2>();
        let is_correct = tensor.get("dtype")?.text() == Some("F16") && rest.is_empty();
        is_correct.then(|| {
            numbers
                .iter()
                .map(|&x| half(u16::from_le_bytes(x)))
                .collect()
        })
    }

    pub fn vector(&self, name: &str, len: usize) -> Option<Vec<f32>> {
        self.numbers(name).filter(|numbers| numbers.len() == len)
    }

    /// The number of rows comes from the file.
    pub fn matrix(&self, name: &str, columns: usize) -> Option<Matrix> {
        let is_correct = self.header.get(name)?.get("shape")?.pair()?[1] == columns;
        let values = self.numbers(name).filter(|_| is_correct)?;
        (!values.is_empty() && values.len().is_multiple_of(columns))
            .then_some(Matrix { columns, values })
    }

    /// A matrix `name.weight` and the values `name.bias`.
    pub fn layer(&self, name: &str, inputs: usize) -> Option<Layer> {
        let weights = self.matrix(&format!("{name}.weight"), inputs)?;
        let bias = self.vector(&format!("{name}.bias"), weights.rows())?;
        Some(Layer { weights, bias })
    }
}

/// Value of a number with 16 bits.
fn half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from(bits >> 10 & 31);
    let fraction = f32::from(bits & 1023) / 1024.0;
    if exponent == 0 {
        sign * fraction * 2f32.powi(-14)
    } else {
        sign * (1.0 + fraction) * 2f32.powi(exponent - 15)
    }
}

#[derive(Debug)]
pub struct Matrix {
    columns: usize,
    /// One row after the other.
    values: Vec<f32>,
}

impl Matrix {
    pub fn from_rows(columns: usize, rows: impl Iterator<Item = f64>) -> Self {
        Self {
            columns,
            values: rows.map(|x| x as f32).collect(),
        }
    }

    pub fn rows(&self) -> usize {
        self.values.len() / self.columns
    }

    /// Multiplies the matrix by the parts of `input`, one after the other.
    pub fn apply(&self, input: &[&[f32]]) -> Vec<f32> {
        self.apply_with(Instructions::best(), input)
    }

    fn apply_with(&self, instructions: Instructions, input: &[&[f32]]) -> Vec<f32> {
        let mut output = vec![0.0; self.rows()];
        instructions.run(Product {
            matrix: self,
            input,
            output: &mut output,
        });
        output
    }
}

struct Product<'a> {
    matrix: &'a Matrix,
    input: &'a [&'a [f32]],
    output: &'a mut [f32],
}

impl Kernel for Product<'_> {
    type Output = ();

    #[inline(always)]
    fn run(self) {
        let rows = self.matrix.values.chunks_exact(self.matrix.columns);
        for (output, mut row) in self.output.iter_mut().zip(rows) {
            for part in self.input {
                let (weights, rest) = row.split_at(part.len());
                *output += dot(weights, part);
                row = rest;
            }
        }
    }
}

/// The sequence of the operations is always the same, so each processor gives
/// the same result.
#[inline(always)]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 16;
    let (a, a_rest) = a.as_chunks::<LANES>();
    let (b, b_rest) = b.as_chunks::<LANES>();
    let mut sums = [0.0; LANES];
    for (a, b) in a.iter().zip(b) {
        for lane in 0..LANES {
            sums[lane] += a[lane] * b[lane];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    sums.iter().sum::<f32>() + rest
}

#[derive(Debug)]
pub struct Layer {
    weights: Matrix,
    bias: Vec<f32>,
}

impl Layer {
    pub fn outputs(&self) -> usize {
        self.bias.len()
    }

    pub fn apply(&self, input: &[&[f32]]) -> Vec<f32> {
        let mut output = self.weights.apply(input);
        for (x, bias) in output.iter_mut().zip(&self.bias) {
            *x += bias;
        }
        output
    }

    /// The same, but negative results are 0.
    pub fn activate(&self, input: &[&[f32]]) -> Vec<f32> {
        let mut output = self.apply(input);
        output.iter_mut().for_each(|x| *x = x.max(0.0));
        output
    }
}

pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[cfg(test)]
mod tests {
    use overseer_cpu::Instructions;

    use super::{Matrix, Tensors, half};

    #[test]
    fn numbers_with_16_bits() {
        let values = [0x0000, 0x3C00, 0xC000, 0x3555, 0x0001, 0x7BFF].map(half);
        let expected = [0.0, 1.0, -2.0, 0.333_251_95, 5.960_464_5e-8, 65504.0];
        assert_eq!(values, expected);
    }

    #[test]
    fn matrix_uses_all_parts_of_the_input() {
        let matrix = Matrix::from_rows(40, (0..80).map(f64::from));
        let input: Vec<f32> = (0..40).map(|n| (n % 3) as f32).collect();
        let expected = |row: usize| -> f32 {
            let product = |n: usize| (row * 40 + n) as f32 * input[n];
            (0..40).map(product).sum()
        };
        for split in [0, 7, 20, 40] {
            let (first, second) = input.split_at(split);
            assert_eq!(matrix.apply(&[first, second]), [expected(0), expected(1)]);
        }
    }

    #[test]
    fn all_instructions_give_the_same_result() {
        let value = |n: u32| (f64::from(n) * 0.7).sin();
        let matrix = Matrix::from_rows(403, (0..403 * 5).map(value));
        let input: Vec<f32> = (0..403).map(|n| value(n * n) as f32).collect();
        let (first, second) = input.split_at(130);
        let expected = matrix.apply(&[first, second]);
        for instructions in Instructions::available() {
            let result = matrix.apply_with(instructions, &[first, second]);
            assert_eq!(result, expected, "{instructions:?}");
        }
    }

    #[test]
    fn incorrect_files_give_nothing() {
        assert!(Tensors::read(b"short").is_none());
        assert!(Tensors::read(&[255; 40]).is_none());
        let header = br#"{"a": {"dtype": "F16", "shape": [1, 2], "data_offsets": [0, 4]}}"#;
        let mut file = (header.len() as u64).to_le_bytes().to_vec();
        file.extend_from_slice(header);
        assert!(Tensors::read(&file).unwrap().matrix("a", 2).is_none());
        file.extend_from_slice(&[0, 0x3C, 0, 0xC0]);
        let tensors = Tensors::read(&file).unwrap();
        assert_eq!(tensors.matrix("a", 2).unwrap().apply(&[&[3.0, 1.0]]), [1.0]);
        assert!(tensors.matrix("a", 1).is_none() && tensors.matrix("b", 2).is_none());
        assert!(tensors.vector("a", 3).is_none());
    }
}
