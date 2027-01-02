// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles the decoder of libopus.
//!
//! The files in `native` contain the version and the options.

const SOURCE: &str = "vendor/opus";

/// The files of the decoder, without the encoder.
const FILES: [(&str, &[&str]); 3] = [
    (
        "celt",
        &[
            "bands",
            "celt",
            "celt_decoder",
            "celt_lpc",
            "cwrs",
            "entcode",
            "entdec",
            "entenc",
            "kiss_fft",
            "laplace",
            "mathops",
            "mdct",
            "modes",
            "pitch",
            "quant_bands",
            "rate",
            "vq",
        ],
    ),
    (
        "silk",
        &[
            "CNG",
            "LPC_analysis_filter",
            "LPC_fit",
            "LPC_inv_pred_gain",
            "NLSF2A",
            "NLSF_decode",
            "NLSF_stabilize",
            "NLSF_unpack",
            "PLC",
            "bwexpander",
            "bwexpander_32",
            "code_signs",
            "dec_API",
            "decode_core",
            "decode_frame",
            "decode_indices",
            "decode_parameters",
            "decode_pitch",
            "decode_pulses",
            "decoder_set_fs",
            "gain_quant",
            "init_decoder",
            "lin2log",
            "log2lin",
            "pitch_est_tables",
            "resampler",
            "resampler_private_AR2",
            "resampler_private_IIR_FIR",
            "resampler_private_down_FIR",
            "resampler_private_up2_HQ",
            "resampler_rom",
            "shell_coder",
            "sort",
            "stereo_MS_to_LR",
            "stereo_decode_pred",
            "sum_sqr_shift",
            "table_LSF_cos",
            "tables_LTP",
            "tables_NLSF_CB_NB_MB",
            "tables_NLSF_CB_WB",
            "tables_gain",
            "tables_other",
            "tables_pitch_lag",
            "tables_pulses_per_block",
        ],
    ),
    (
        "src",
        &[
            "extensions",
            "opus",
            "opus_decoder",
            "opus_multistream",
            "opus_multistream_decoder",
        ],
    ),
];

fn main() {
    for folder in ["adapter", "vendor", "build.rs"] {
        println!("cargo:rerun-if-changed={folder}");
    }
    let mut build = cc::Build::new();
    build
        // The warnings are for the authors of libopus, not for us.
        .warnings(false)
        .cargo_warnings(false)
        .define("HAVE_CONFIG_H", None)
        .include("adapter");
    for folder in ["include", "celt", "silk", "src"] {
        build.include(format!("{SOURCE}/{folder}"));
    }
    if build.get_compiler().is_like_msvc() {
        // The usual rules for numbers, also in the newest compiler: no change
        // of the sequence of operations, and no FMA instructions.
        build.std("c11").flag("/fp:precise");
    } else {
        // GCC uses FMA instructions on ARM if this option is not there. They
        // round differently, so that the samples are less similar to x86.
        build.std("gnu11").flag("-ffp-contract=off");
    }
    for (folder, files) in FILES {
        build.files(
            files
                .iter()
                .map(|file| format!("{SOURCE}/{folder}/{file}.c")),
        );
    }
    build.compile("overseer_opus");
}
