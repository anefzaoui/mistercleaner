//! What Tools > Browser Plugins (#23) asks of Windows beyond [`super::programs`]: the language
//! Windows shows itself in, and starting a browser as the desktop's own user. Every function is one
//! Windows 7 SP1 has.

use std::ffi::OsStr;
use std::path::Path;

/// The language Windows shows this account (`pt-BR`); empty when it doesn't say.
pub fn language() -> String {
    // SAFETY: no arguments.
    let ui = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    super::lcid_tag(ui.into()).unwrap_or_default()
}

/// Starts `program` with `argument` as the desktop's own user, not as administrator, the way
/// [`super::open_as_desktop`] opens an address. Blocks until the shell answered: call it on a
/// thread of its own.
pub fn start(program: &Path, argument: &str) -> std::io::Result<()> {
    use windows::Win32::System::Variant::VARIANT;
    use windows::core::BSTR;
    let os: &OsStr = program.as_os_str();
    let program = BSTR::from_wide(&super::wide_os(os));
    let argument = BSTR::from(argument);
    super::with_com(|| {
        let shell = super::desktop_shell()?;
        let (argument, empty) = (VARIANT::from(argument.clone()), VARIANT::default());
        // SAFETY: a COM call with its documented arguments, each a local that outlives it.
        unsafe { shell.ShellExecute(&program, &argument, &empty, &empty, &empty) }
    })
    .map_err(|e| std::io::Error::other(format!("the desktop's shell: {e}")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_names_its_language() {
        let l = super::language();
        assert!(l.len() >= 2 && !l.contains(['\\', '/', '.']), "{l}");
    }
}
