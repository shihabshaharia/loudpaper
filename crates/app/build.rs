// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Puts Loudpaper's icon and version into loudpaper.exe. Nothing to do on a Mac: its app bundle has them.

fn main() {
    println!("cargo:rerun-if-changed=icon/Loudpaper.ico");
    println!("cargo:rerun-if-changed=icon/loudpaper.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = format!("VERSION_NUMBERS={},0", version.replace('.', ","));
    let words = format!("VERSION_WORDS=\"{version}\"");
    embed_resource::compile("icon/loudpaper.rc", [numbers, words]).manifest_required().unwrap();
}
