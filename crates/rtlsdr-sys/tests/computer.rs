// SPDX-License-Identifier: AGPL-3.0-only

//! Uses the real USB functions of the computer. The result depends on the
//! dongles that are connected, but this must operate without one.

#[test]
fn reads_the_list_of_the_computer() {
    let dongles = rtlsdr_sys::list();
    println!("{dongles:?}");
    let next = u32::try_from(dongles.len()).unwrap();
    assert_eq!(
        rtlsdr_sys::Device::open(next).unwrap_err(),
        rtlsdr_sys::Error::NotFound
    );
}
