//! Whose account this program runs as, beside whose desktop it shows on. Started with another
//! administrator's name and password, Mister Cleaner sees that account's apps, programs and
//! settings, not those of the person looking at it: a page that lists them has to say so.

use std::ptr::null_mut;

use super::{Token, icon};

/// An account's name and where it is from: the PC's own name, or its domain's.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Account {
    name: String,
    domain: String,
}

impl Account {
    /// Windows compares both without regard to letter case.
    fn is(&self, other: &Account) -> bool {
        self.name.to_lowercase() == other.name.to_lowercase()
            && self.domain.to_lowercase() == other.domain.to_lowercase()
    }
}

/// Two accounts' names: this program runs as one, on the desktop of the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherAccount {
    /// The account this program runs as.
    pub ours: String,
    /// The account signed in to this desktop.
    pub desktop: String,
}

/// Both names when this program runs as another account than the one signed in to this desktop;
/// none when they are the same, or when Windows doesn't say (the log has it then). It may ask a
/// domain's server: never called on the window's thread.
pub fn other_account() -> Option<OtherAccount> {
    match (own(), signed_in()) {
        (Some((own, id)), Some(signed_in)) => match same(&own, &id, &signed_in, id_of) {
            Some(true) => None,
            Some(false) => Some(OtherAccount {
                ours: own.name,
                desktop: signed_in.name,
            }),
            None => {
                tracing::warn!("whose account this is isn't known: the desktop's has no id");
                None
            }
        },
        (own, signed_in) => {
            // Which one is missing, never a name: the log is part of what people send.
            tracing::warn!(
                "whose account this is isn't known (this program's: {}, the desktop's: {})",
                own.is_some(),
                signed_in.is_some()
            );
            None
        }
    }
}

/// Whether the program's own account (its name and its id) is the desktop's. The two names come
/// from different parts of Windows, which may write one account in two ways (after it was renamed,
/// say), so names that differ prove nothing: the ids decide. None when the desktop's isn't found.
fn same(
    own: &Account,
    own_id: &[u8],
    desktop: &Account,
    id_of: impl FnOnce(&Account) -> Option<Vec<u8>>,
) -> Option<bool> {
    if own.is(desktop) {
        return Some(true);
    }
    id_of(desktop).map(|id| id == own_id)
}

/// The bytes of an account's id (its SID).
///
/// # Safety
/// `sid` points to a valid SID.
unsafe fn id_bytes(sid: windows_sys::Win32::Security::PSID) -> Vec<u8> {
    let sid = sid.cast::<u8>();
    // SAFETY: a SID is eight bytes, the second of which counts the four-byte numbers after them.
    unsafe { std::slice::from_raw_parts(sid, 8 + 4 * usize::from(*sid.add(1))).to_vec() }
}

/// The id Windows has for an account's name; none when it knows none, or can't be asked now.
fn id_of(account: &Account) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::LookupAccountNameW;
    let name = super::wide(&format!("{}\\{}", account.domain, account.name));
    // The longest SID there is has 68 bytes; numbers, so that it is aligned as Windows' own.
    let mut sid = [0u32; 17];
    let mut sid_len = size_of_val(&sid) as u32;
    let mut domain = [0u16; 257];
    let mut domain_len = domain.len() as u32;
    let mut kind = 0;
    // SAFETY: a name with its end; both buffers are as long as said and outlive the call.
    let ok = unsafe {
        LookupAccountNameW(
            null_mut(),
            name.as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut sid_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut kind,
        )
    };
    // SAFETY: the call wrote a valid SID.
    (ok != 0).then(|| unsafe { id_bytes(sid.as_mut_ptr().cast()) })
}

/// The account in this program's token, and its id.
fn own() -> Option<(Account, Vec<u8>)> {
    use windows_sys::Win32::Security::{LookupAccountSidW, TOKEN_USER, TokenUser};
    let buf = Token::open()?.info(TokenUser)?;
    // SAFETY: GetTokenInformation wrote a TOKEN_USER at the buffer's start; its SID points into
    // the same buffer, alive for this function.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    // Longer than any account's (20) or domain's (15), or a DNS name (255).
    let (mut name, mut domain) = ([0u16; 257], [0u16; 257]);
    let (mut name_len, mut domain_len) = (name.len() as u32, domain.len() as u32);
    let mut kind = 0;
    // SAFETY: a valid SID; both buffers are as long as said and outlive the call.
    let ok = unsafe {
        LookupAccountSidW(
            null_mut(),
            user.User.Sid,
            name.as_mut_ptr(),
            &mut name_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut kind,
        )
    };
    let account = (ok != 0).then(|| Account {
        name: icon::until_nul(&name),
        domain: icon::until_nul(&domain),
    })?;
    // SAFETY: the token's valid SID, in the buffer still alive.
    Some((account, unsafe { id_bytes(user.User.Sid) }))
}

/// The account signed in to the session this program shows in; none in a session nobody signed
/// in to (a service's).
fn signed_in() -> Option<Account> {
    use windows_sys::Win32::System::RemoteDesktop::{WTSDomainName, WTSUserName};
    Some(Account {
        name: session(WTSUserName)?,
        domain: session(WTSDomainName)?,
    })
}

/// A text Windows has of this session; none when it is empty.
fn session(what: windows_sys::Win32::System::RemoteDesktop::WTS_INFO_CLASS) -> Option<String> {
    use windows_sys::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory, WTSQuerySessionInformationW,
    };
    let mut text = null_mut();
    let mut bytes = 0;
    // SAFETY: `text` receives a buffer Windows allocates, of `bytes` bytes.
    let ok = unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            what,
            &mut text,
            &mut bytes,
        )
    };
    if ok == 0 || text.is_null() {
        return None;
    }
    // SAFETY: the buffer just given, `bytes` long, read before it is freed, once.
    let got = unsafe {
        let got = icon::until_nul(std::slice::from_raw_parts(text, bytes as usize / 2));
        WTSFreeMemory(text.cast());
        got
    };
    (!got.is_empty()).then_some(got)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_compared_by_name_and_place_in_any_case() {
        let a = |name: &str, domain: &str| Account {
            name: name.into(),
            domain: domain.into(),
        };
        assert!(a("Ann", "OFFICE").is(&a("ann", "office")));
        assert!(!a("Ann", "OFFICE").is(&a("Ann", "ANNS-PC")));
        assert!(!a("Ann", "OFFICE").is(&a("Admin", "OFFICE")));
    }

    #[test]
    fn names_that_differ_are_settled_by_the_ids() {
        let a = |name: &str| Account {
            name: name.into(),
            domain: "OFFICE".into(),
        };
        let never = |_: &Account| panic!("the names agree: nothing to look up");
        assert_eq!(same(&a("Ann"), &[1], &a("ann"), never), Some(true));
        let id = |id: u8| move |_: &Account| Some(vec![id]);
        assert_eq!(
            same(&a("Ann"), &[1], &a("Ann Before"), id(1)),
            Some(true),
            "one account under two names"
        );
        assert_eq!(same(&a("Ann"), &[1], &a("Admin"), id(2)), Some(false));
        assert_eq!(same(&a("Ann"), &[1], &a("Gone"), |_| None), None);
    }

    /// Windows names this program's own account, and finds its id again by that name. (Nobody is
    /// signed in on a build server, so what the session says isn't asked here.) No name is printed.
    #[test]
    fn this_programs_account_has_a_name_that_leads_to_its_id() {
        let (own, id) = own().expect("this account's name");
        assert!(!own.name.is_empty());
        assert!(id_of(&own) == Some(id), "its name leads to another id");
        let nobody = Account {
            name: "no-such-account-here".into(),
            domain: own.domain,
        };
        assert!(id_of(&nobody).is_none());
    }

    /// In a test machine, on its desktop: started as the signed-in person there is nothing to
    /// say; as another account (`MCL_TEST_OTHER_ACCOUNT` holds its name), both names.
    #[test]
    #[ignore = "its answer depends on who starts it: run in a test machine"]
    fn vm_whose_account_this_is() {
        let ours = std::env::var("MCL_TEST_OTHER_ACCOUNT").ok();
        let desktop = signed_in().expect("somebody is signed in to this session");
        let wanted = ours.map(|ours| OtherAccount {
            ours,
            desktop: desktop.name,
        });
        assert_eq!(other_account(), wanted);
    }
}
