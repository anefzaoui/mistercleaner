//! A packaged app's picture for the look it is shown in.

use super::{Pixels, Root, fit, manifest_logo, package_asset, png_file};

/// The list picture of the packaged app installed in `root`, `px` x `px`.
pub fn picture(
    root: &Root,
    px: u32,
    _dark: bool,
    _accent: fn() -> Option<[u8; 3]>,
) -> Option<Pixels> {
    let xml = root.manifest(&root.dir().join("AppxManifest.xml"))?;
    let logo = manifest_logo(&xml)?;
    Some(fit(png_file(root, &package_asset(root, &logo, px)?)?, px))
}

#[cfg(test)]
mod tests;
