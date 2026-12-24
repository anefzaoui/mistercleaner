//! winget's interface for programs (`Microsoft.Management.Deployment`), as far as Mister Cleaner
//! uses it: each interface's identifier, and its functions in their order.
//!
//! From Microsoft's published definition, `PackageManager.idl` of github.com/microsoft/winget-cli
//! (MIT, ATTRIBUTION.md). The `windows` crate has none of it. A function that isn't called keeps
//! its place as a [`Skip`].
//!
//! The lists and the waiting objects are Windows' own generic interfaces. winget hands them over
//! as what they are, so they are never asked for by an identifier, and have none here.

use std::ffi::c_void;

use windows::core::{GUID, HRESULT, HSTRING, IInspectable_Vtbl, IUnknown, Interface, Result};

/// A function that gives one value.
type Get<T> = unsafe extern "system" fn(*mut c_void, *mut T) -> HRESULT;
/// A function that gives an object or a text.
type GetPtr = Get<*mut c_void>;
/// A function that takes one value.
type Set<T> = unsafe extern "system" fn(*mut c_void, T) -> HRESULT;
/// A function that takes one value and gives an object or a text.
type Ask<T> = unsafe extern "system" fn(*mut c_void, T, *mut *mut c_void) -> HRESULT;
/// A function that isn't called here.
type Skip = usize;

macro_rules! interface {
    ($(#[$doc:meta])* $name:ident, $table:ident, $iid:literal, { $($slot:ident: $kind:ty,)* }) => {
        $(#[$doc])*
        // Read through `Interface` only.
        #[allow(dead_code)]
        #[repr(transparent)]
        #[derive(Clone)]
        pub struct $name(IUnknown);

        // The functions that aren't called hold the places of the others.
        #[allow(dead_code)]
        #[repr(C)]
        pub struct $table {
            base: IInspectable_Vtbl,
            $($slot: $kind,)*
        }

        // SAFETY: `$name` is one interface pointer, and `$table` is that interface's functions in
        // the order of Microsoft's definition.
        unsafe impl Interface for $name {
            type Vtable = $table;
            const IID: GUID = GUID::from_u128($iid);
        }
    };
}

/// The identifier of what is only received, never asked for.
macro_rules! received {
    ($(#[$doc:meta])* $name:ident, $table:ident, { $($slot:ident: $kind:ty,)* }) => {
        interface!($(#[$doc])* $name, $table, 0, { $($slot: $kind,)* });
    };
}

interface!(Manager, ManagerTable, 0xb375e3b9_f2e0_5c93_87a7_b67497f7e593, {
    catalogs: Skip,
    predefined: Ask<i32>,
    local: Skip,
    by_name: Skip,
    composite: Ask<*mut c_void>,
    install: Skip,
});
interface!(Manager3, Manager3Table, 0x0e93b929_7276_5932_9b3d_b401a4210d97, {
    upgrade: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> HRESULT,
    uninstall: Skip,
    uninstall_progress: Skip,
});
interface!(
    /// A source that isn't open yet.
    Reference, ReferenceTable, 0x84354608_3c95_55f0_8836_78ada3d2c203, {
    is_composite: Skip,
    info: Skip,
    connect_async: GetPtr,
    connect: Skip,
});
interface!(Reference3, Reference3Table, 0x10fd6007_da3d_529c_a917_9138aae34c2e, {
    agreements: GetPtr,
    accept: Skip,
    set_accept: Set<u8>,
});
interface!(Agreement, AgreementTable, 0xae4fc30f_01eb_519e_afe6_e60947022e9d, {
    label: GetPtr,
    text: GetPtr,
    url: GetPtr,
});
interface!(CompositeOptions, CompositeOptionsTable, 0x21abaa76_089d_51c5_a745_c85eefe70116, {
    catalogs: GetPtr,
    behavior: Skip,
    set_behavior: Set<i32>,
});
interface!(Connected, ConnectedTable, 0x7e9bd693_9a94_5ec9_8eaf_70a8156b873d, {
    status: Get<i32>,
    catalog: GetPtr,
});
interface!(Connected2, Connected2Table, 0xabaf2609_ee22_5bb0_b1e4_a390eec631fc, {
    code: Get<i32>,
});
interface!(Catalog, CatalogTable, 0x036a0492_9532_54e2_84a0_b4418e4403b4, {
    is_composite: Skip,
    info: Skip,
    find_async: Ask<*mut c_void>,
    find: Skip,
});
interface!(FindOptions, FindOptionsTable, 0xa5270edd_7da7_57a3_bace_f2593553561f, {
    selectors: Skip,
    filters: Skip,
    limit: Skip,
    set_limit: Skip,
});
interface!(Matches, MatchesTable, 0x8760dc7a_a46b_5511_9986_826f8b0a0941, {
    status: Get<i32>,
    matches: GetPtr,
    cut: Skip,
});
interface!(Matches2, Matches2Table, 0xfc45b470_7290_5a4b_925f_52b1d73fc58b, {
    code: Get<i32>,
});
interface!(Match, MatchTable, 0x5500b7ae_25eb_5cd4_8fbb_9d1cb23b5696, {
    package: GetPtr,
    criteria: Skip,
});
interface!(Package, PackageTable, 0x7aceab52_4735_53d5_8fd1_8cf7f64838dc, {
    id: GetPtr,
    name: GetPtr,
    installed: GetPtr,
    available: GetPtr,
    default: GetPtr,
    info: Skip,
    has_update: Get<u8>,
});
interface!(Version, VersionTable, 0x13202ae0_8f11_58dd_a91c_917df75c6dc0, {
    metadata: Ask<i32>,
    id: Skip,
    display_name: GetPtr,
    version: GetPtr,
    channel: Skip,
    families: GetPtr,
    product_codes: GetPtr,
    catalog: Skip,
});
interface!(Version2, Version2Table, 0x69be5693_63b7_52d5_a66d_c3fc132c1c9b, {
    compare: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i32) -> HRESULT,
});
interface!(
    /// A version a source has.
    VersionId, VersionIdTable, 0x75a4b385_ee41_5607_a6c3_eb4dcb348093, {
    catalog: Skip,
    version: GetPtr,
    channel: Skip,
});
interface!(InstallOptions, InstallOptionsTable, 0x6ee9db69_ab48_5e72_a474_33a924cd23b3, {
    version: Skip,
    set_version: Set<*mut c_void>,
});
interface!(InstallOptions3, InstallOptions3Table, 0x95c289ad_5c59_52cc_aa06_383274c98440, {
    from_unknown: Skip,
    set_from_unknown: Set<u8>,
});
interface!(InstallOptions5, InstallOptions5Table, 0xcda16279_1ebe_58e4_b976_6cc94d891dd9, {
    arguments: Skip,
    set_arguments: Skip,
    accept: Skip,
    set_accept: Set<u8>,
});
interface!(Installed, InstalledTable, 0x0d00ed2d_448b_58c4_8e12_5bb808845fa5, {
    correlation: Skip,
    restart: Get<u8>,
    status: Get<i32>,
    code: Get<i32>,
});
interface!(Installed2, Installed2Table, 0xa3e71b86_d480_5079_981a_60733e445adf, {
    installer: Get<u32>,
});
interface!(
    /// Windows' `IAsyncInfo`: what is being waited for.
    Waiting, WaitingTable, 0x00000036_0000_0000_c000_000000000046, {
    id: Skip,
    status: Get<i32>,
    code: Get<i32>,
    cancel: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    close: Skip,
});
received!(
    /// `IVectorView<T>`.
    View, ViewTable, {
    at: Ask<u32>,
    size: Get<u32>,
    index_of: Skip,
    many: Skip,
});
received!(
    /// `IVector<T>`.
    Many, ManyTable, {
    at: Skip,
    size: Skip,
    view: Skip,
    index_of: Skip,
    set: Skip,
    insert: Skip,
    remove: Skip,
    append: Set<*mut c_void>,
});
received!(
    /// `IAsyncOperation<T>`.
    Pending, PendingTable, {
    set_completed: Skip,
    completed: Skip,
    results: GetPtr,
});
received!(
    /// `IAsyncOperationWithProgress<T, P>`.
    PendingWithProgress, PendingWithProgressTable, {
    set_progress: Skip,
    progress: Skip,
    set_completed: Skip,
    completed: Skip,
    results: GetPtr,
});

/// winget's classes, as its own package registers them for other programs.
pub const MANAGER: GUID = GUID::from_u128(0xc53a4f16_787e_42a4_b304_29effb4bf597);
pub const FIND_OPTIONS: GUID = GUID::from_u128(0x572ded96_9c60_4526_8f92_ee7d91d38c1a);
pub const COMPOSITE_OPTIONS: GUID = GUID::from_u128(0x526534b8_7e46_47c8_8416_b1685c327d37);
pub const INSTALL_OPTIONS: GUID = GUID::from_u128(0x1095f097_eb96_453b_b4e6_1613637f3b14);

/// A null pointer where an object was due.
const E_POINTER: HRESULT = HRESULT(0x8000_4003_u32 as i32);

/// The object in `p`, whose reference is handed over.
///
/// # Safety
/// `p` is null or an owned pointer to an interface of type `T`.
unsafe fn object<T: Interface>(p: *mut c_void) -> Result<T> {
    if p.is_null() {
        return Err(E_POINTER.into());
    }
    // SAFETY: the caller's promise, and not null.
    Ok(unsafe { T::from_raw(p) })
}

/// The object `f` of `this` gives.
///
/// # Safety
/// `f` is from `this`'s own table, and gives a `T`.
unsafe fn object_of<T: Interface>(this: &impl Interface, f: GetPtr) -> Result<T> {
    // SAFETY: the caller's promise; `p` outlives the call, and is an owned pointer after it.
    unsafe {
        let mut p = std::ptr::null_mut();
        f(this.as_raw(), &mut p).ok()?;
        object(p)
    }
}

/// The value `f` of `this` gives.
///
/// # Safety
/// `f` is from `this`'s own table.
unsafe fn value_of<T: Default>(this: &impl Interface, f: Get<T>) -> Result<T> {
    let mut v = T::default();
    // SAFETY: the caller's promise; `v` outlives the call.
    unsafe { f(this.as_raw(), &mut v) }.ok()?;
    Ok(v)
}

/// The text in `p`, which is freed.
///
/// # Safety
/// `p` is null (an empty text) or an owned `HSTRING`.
unsafe fn text(p: *mut c_void) -> String {
    // SAFETY: an HSTRING is that one pointer, null for an empty one.
    unsafe { std::mem::transmute::<*mut c_void, HSTRING>(p) }.to_string_lossy()
}

/// The text `f` of `this` gives.
///
/// # Safety
/// `f` is from `this`'s own table, and gives an `HSTRING`.
unsafe fn text_of(this: &impl Interface, f: GetPtr) -> Result<String> {
    // SAFETY: the caller's promise; `p` outlives the call.
    unsafe {
        let mut p = std::ptr::null_mut();
        f(this.as_raw(), &mut p).ok()?;
        Ok(text(p))
    }
}

/// An `HSTRING` as an argument: still `s`'s own.
fn lent(s: &HSTRING) -> *mut c_void {
    // SAFETY: an HSTRING is one pointer; the copy isn't freed.
    unsafe { std::mem::transmute_copy(s) }
}

impl Manager {
    /// The source Microsoft's community keeps, `winget` (`OpenWindowsCatalog`).
    pub fn community(&self) -> Result<Reference> {
        let mut p = std::ptr::null_mut();
        // SAFETY: its own function; it gives a PackageCatalogReference.
        unsafe {
            (self.vtable().predefined)(self.as_raw(), 0, &mut p).ok()?;
            object(p)
        }
    }

    pub fn composite(&self, options: &CompositeOptions) -> Result<Reference> {
        let mut p = std::ptr::null_mut();
        // SAFETY: as above, with an object of the class it takes.
        unsafe {
            (self.vtable().composite)(self.as_raw(), options.as_raw(), &mut p).ok()?;
            object(p)
        }
    }

    pub fn upgrade(
        &self,
        package: &Package,
        options: &InstallOptions,
    ) -> Result<PendingWithProgress> {
        let this: Manager3 = self.cast()?;
        let mut p = std::ptr::null_mut();
        // SAFETY: its own function, with objects of the classes it takes; it gives an
        // IAsyncOperationWithProgress.
        unsafe {
            (this.vtable().upgrade)(this.as_raw(), package.as_raw(), options.as_raw(), &mut p)
                .ok()?;
            object(p)
        }
    }
}

impl Reference {
    pub fn connect(&self) -> Result<Pending> {
        // SAFETY: its own function; it gives an IAsyncOperation.
        unsafe { object_of(self, self.vtable().connect_async) }
    }

    /// The terms the source wants accepted: label, text and address of each. Before that it is
    /// told that nobody accepted them: winget's interface takes them as accepted otherwise.
    pub fn terms(&self) -> Result<Vec<[String; 3]>> {
        let this: Reference3 = self.cast()?;
        // SAFETY: its own functions: a boolean, and an IVectorView of SourceAgreement.
        let all: View = unsafe {
            (this.vtable().set_accept)(this.as_raw(), 0).ok()?;
            object_of(&this, this.vtable().agreements)?
        };
        all.objects::<Agreement>()?
            .into_iter()
            .map(|a| {
                let t = a.vtable();
                // SAFETY: its own functions, texts all.
                unsafe {
                    Ok([
                        text_of(&a, t.label)?,
                        text_of(&a, t.text)?,
                        text_of(&a, t.url)?,
                    ])
                }
            })
            .collect()
    }
}

impl CompositeOptions {
    /// The programs of this PC, compared with `source` (`LocalCatalogs`).
    pub fn installed_with(&self, source: &Reference) -> Result<()> {
        // SAFETY: its own functions: an IVector of PackageCatalogReference, which takes one more
        // (and holds it itself), and a number.
        unsafe {
            let all: Many = object_of(self, self.vtable().catalogs)?;
            (all.vtable().append)(all.as_raw(), source.as_raw()).ok()?;
            (self.vtable().set_behavior)(self.as_raw(), 0).ok()
        }
    }
}

impl Connected {
    pub fn status(&self) -> Result<i32> {
        // SAFETY: its own function.
        unsafe { value_of(self, self.vtable().status) }
    }

    /// winget's error code; 0 when it gives none.
    pub fn code(&self) -> i32 {
        self.cast::<Connected2>()
            // SAFETY: its own function; an HRESULT is an i32.
            .and_then(|this| unsafe { value_of(&this, this.vtable().code) })
            .unwrap_or(0)
    }

    pub fn catalog(&self) -> Result<Catalog> {
        // SAFETY: its own function; it gives a PackageCatalog.
        unsafe { object_of(self, self.vtable().catalog) }
    }
}

impl Catalog {
    pub fn find(&self, options: &FindOptions) -> Result<Pending> {
        let mut p = std::ptr::null_mut();
        // SAFETY: its own function, with an object of the class it takes; it gives an
        // IAsyncOperation.
        unsafe {
            (self.vtable().find_async)(self.as_raw(), options.as_raw(), &mut p).ok()?;
            object(p)
        }
    }
}

impl Matches {
    pub fn status(&self) -> Result<i32> {
        // SAFETY: its own function.
        unsafe { value_of(self, self.vtable().status) }
    }

    /// winget's error code; 0 when it gives none.
    pub fn code(&self) -> i32 {
        self.cast::<Matches2>()
            // SAFETY: its own function; an HRESULT is an i32.
            .and_then(|this| unsafe { value_of(&this, this.vtable().code) })
            .unwrap_or(0)
    }

    /// The matches: an IVectorView of [`Match`].
    pub fn all(&self) -> Result<View> {
        // SAFETY: its own function.
        unsafe { object_of(self, self.vtable().matches) }
    }
}

impl Match {
    pub fn package(&self) -> Result<Package> {
        // SAFETY: its own function; it gives a CatalogPackage.
        unsafe { object_of(self, self.vtable().package) }
    }
}

impl Package {
    pub fn id(&self) -> Result<String> {
        // SAFETY: its own function, a text.
        unsafe { text_of(self, self.vtable().id) }
    }

    pub fn name(&self) -> Result<String> {
        // SAFETY: its own function, a text.
        unsafe { text_of(self, self.vtable().name) }
    }

    pub fn installed(&self) -> Result<Version> {
        // SAFETY: its own function; it gives a PackageVersionInfo.
        unsafe { object_of(self, self.vtable().installed) }
    }

    /// The version winget would install. It asks the source's server for its details.
    pub fn offered(&self) -> Result<Version> {
        // SAFETY: its own function; it gives a PackageVersionInfo.
        unsafe { object_of(self, self.vtable().default) }
    }

    /// The versions the source has, the newest first.
    pub fn available(&self) -> Result<View> {
        // SAFETY: its own function; it gives an IVectorView of PackageVersionId.
        unsafe { object_of(self, self.vtable().available) }
    }

    pub fn has_update(&self) -> Result<bool> {
        // SAFETY: its own function; a WinRT boolean is one byte.
        Ok(unsafe { value_of(self, self.vtable().has_update) }? != 0)
    }
}

/// `PackageVersionMetadataField`.
pub const LOCATION: i32 = 2;
pub const PUBLISHER: i32 = 5;

impl Version {
    pub fn version(&self) -> Result<String> {
        // SAFETY: its own function, a text.
        unsafe { text_of(self, self.vtable().version) }
    }

    pub fn name(&self) -> Result<String> {
        // SAFETY: its own function, a text.
        unsafe { text_of(self, self.vtable().display_name) }
    }

    pub fn metadata(&self, field: i32) -> Result<String> {
        let mut p = std::ptr::null_mut();
        // SAFETY: its own function: a number in, a text out.
        unsafe {
            (self.vtable().metadata)(self.as_raw(), field, &mut p).ok()?;
            Ok(text(p))
        }
    }

    pub fn families(&self) -> Result<Vec<String>> {
        // SAFETY: its own function; it gives an IVectorView of texts.
        unsafe { object_of::<View>(self, self.vtable().families)?.texts() }
    }

    pub fn product_codes(&self) -> Result<Vec<String>> {
        // SAFETY: its own function; it gives an IVectorView of texts.
        unsafe { object_of::<View>(self, self.vtable().product_codes)?.texts() }
    }

    /// Whether it is surely older than `other`, by winget's own rules.
    pub fn is_older_than(&self, other: &str) -> Result<bool> {
        /// `CompareResult::Lesser`.
        const LESSER: i32 = 1;
        let this: Version2 = self.cast()?;
        let other = HSTRING::from(other);
        let mut result = 0;
        // SAFETY: its own function: a text it only reads, and a number out.
        unsafe { (this.vtable().compare)(this.as_raw(), lent(&other), &mut result) }.ok()?;
        Ok(result == LESSER)
    }
}

impl VersionId {
    pub fn version(&self) -> Result<String> {
        // SAFETY: its own function, a text.
        unsafe { text_of(self, self.vtable().version) }
    }
}

impl InstallOptions {
    /// Exactly `version`, with no terms accepted; `from_unknown`: also when the installed version
    /// isn't known.
    pub fn set(&self, version: &VersionId, from_unknown: bool) -> Result<()> {
        // Without these options winget takes a program's terms as accepted, so a winget too old
        // for them isn't asked to install anything.
        let terms: InstallOptions5 = self.cast()?;
        // SAFETY: each its own function, with a boolean or an object of the class it takes.
        unsafe {
            (terms.vtable().set_accept)(terms.as_raw(), 0).ok()?;
            (self.vtable().set_version)(self.as_raw(), version.as_raw()).ok()?;
        }
        if from_unknown {
            let this: InstallOptions3 = self.cast()?;
            // SAFETY: as above.
            unsafe { (this.vtable().set_from_unknown)(this.as_raw(), 1) }.ok()?;
        }
        Ok(())
    }
}

impl Installed {
    /// Its status, winget's error code, the installer's, and winget's word on a restart.
    pub fn read(&self) -> Result<(i32, i32, u32, bool)> {
        let t = self.vtable();
        // SAFETY: each its own function; an HRESULT is an i32, a WinRT boolean one byte.
        unsafe {
            let installer = self
                .cast::<Installed2>()
                .and_then(|this| value_of(&this, this.vtable().installer))
                .unwrap_or(0);
            Ok((
                value_of(self, t.status)?,
                value_of(self, t.code)?,
                installer,
                value_of(self, t.restart)? != 0,
            ))
        }
    }
}

impl View {
    pub fn size(&self) -> Result<u32> {
        // SAFETY: its own function.
        unsafe { value_of(self, self.vtable().size) }
    }

    /// Element `n`. The caller knows what the list holds: a `T`.
    pub fn at<T: Interface>(&self, n: u32) -> Result<T> {
        let mut p = std::ptr::null_mut();
        // Asked for by its identifier, so that a wrong `T` is an error and not a wrong call.
        // SAFETY: its own function; what a list of objects gives is an IUnknown at least.
        let any: IUnknown = unsafe {
            (self.vtable().at)(self.as_raw(), n, &mut p).ok()?;
            object(p)?
        };
        any.cast()
    }

    fn objects<T: Interface>(&self) -> Result<Vec<T>> {
        (0..self.size()?).map(|n| self.at(n)).collect()
    }

    /// # Safety
    /// It is a list of texts.
    unsafe fn texts(&self) -> Result<Vec<String>> {
        (0..self.size()?)
            .map(|n| {
                let mut p = std::ptr::null_mut();
                // SAFETY: its own function; the caller says that it gives an HSTRING.
                unsafe {
                    (self.vtable().at)(self.as_raw(), n, &mut p).ok()?;
                    Ok(text(p))
                }
            })
            .collect()
    }
}

/// What is waited for, and what it gives in the end.
pub trait Wait: Interface {
    fn result<T: Interface>(&self) -> Result<T>;
}

impl Wait for Pending {
    fn result<T: Interface>(&self) -> Result<T> {
        // SAFETY: its own function; what it gives is an IUnknown at least, asked for as a `T`.
        unsafe { object_of::<IUnknown>(self, self.vtable().results) }?.cast()
    }
}

impl Wait for PendingWithProgress {
    fn result<T: Interface>(&self) -> Result<T> {
        // SAFETY: as above.
        unsafe { object_of::<IUnknown>(self, self.vtable().results) }?.cast()
    }
}

/// `AsyncStatus`, and an error's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Ready,
    Cancelled,
    Failed(i32),
}

impl Waiting {
    pub fn state(&self) -> Result<State> {
        // SAFETY: its own functions; an HRESULT is an i32.
        unsafe {
            Ok(match value_of(self, self.vtable().status)? {
                0 => State::Running,
                1 => State::Ready,
                2 => State::Cancelled,
                _ => State::Failed(value_of(self, self.vtable().code)?),
            })
        }
    }

    /// Asks it to end; whether it does is its own matter.
    pub fn cancel(&self) {
        // SAFETY: its own function, without arguments. An error leaves it running.
        let _ = unsafe { (self.vtable().cancel)(self.as_raw()) };
    }
}
