//! A packaged app's picture for the look it is shown in.

use super::{On, Pixels, Root, fit, manifest_logo, package_asset, png_file};

/// The list picture of the packaged app installed in `root`, `px` x `px`.
pub fn picture(
    root: &Root,
    px: u32,
    dark: bool,
    _accent: fn() -> Option<[u8; 3]>,
) -> Option<Pixels> {
    let xml = root.manifest(&root.dir().join("AppxManifest.xml"))?;
    let logo = manifest_logo(&xml)?;
    let on = if dark { On::Dark } else { On::Light };
    let file = package_asset(root, &logo, px, on)?;
    Some(fit(png_file(root, &file)?, px))
}

#[cfg(test)]
mod tests;
