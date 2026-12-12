//! The app's `UserDefaults` domain, for persisted state (LLP 1116 D5):
//! CoreFoundation's preferences under the app's id, through their C
//! interface on the main thread, never through Swift. Each persisted state
//! is one string value, `exact.state.<name>` → its JSON text, so `defaults
//! read <app id>` shows them. A preference, never the Keychain: a setting
//! is not a secret, and the Keychain outlives the app.
#![allow(unsafe_code)]

use std::ffi::c_void;

type CFTypeRef = *const c_void;
type CFIndex = isize;

#[repr(C)]
struct CFRange {
    location: CFIndex,
    length: CFIndex,
}

const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFPreferencesCurrentUser: CFTypeRef;
    static kCFPreferencesAnyHost: CFTypeRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFRelease(value: CFTypeRef);
    fn CFGetTypeID(value: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringCreateWithBytes(
        allocator: CFTypeRef,
        bytes: *const u8,
        length: CFIndex,
        encoding: u32,
        external: u8,
    ) -> CFTypeRef;
    fn CFStringGetLength(string: CFTypeRef) -> CFIndex;
    fn CFStringGetBytes(
        string: CFTypeRef,
        range: CFRange,
        encoding: u32,
        loss: u8,
        external: u8,
        buffer: *mut u8,
        max: CFIndex,
        used: *mut CFIndex,
    ) -> CFIndex;
    fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> CFTypeRef;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    fn CFPreferencesCopyAppValue(key: CFTypeRef, app: CFTypeRef) -> CFTypeRef;
    fn CFPreferencesSetAppValue(key: CFTypeRef, value: CFTypeRef, app: CFTypeRef);
    fn CFPreferencesCopyKeyList(app: CFTypeRef, user: CFTypeRef, host: CFTypeRef) -> CFTypeRef;
    fn CFPreferencesAppSynchronize(app: CFTypeRef) -> u8;
    fn CFBundleGetMainBundle() -> CFTypeRef;
    fn CFBundleGetIdentifier(bundle: CFTypeRef) -> CFTypeRef;
    fn CFBundleGetValueForInfoDictionaryKey(bundle: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFURLCopyFileSystemPath(url: CFTypeRef, style: CFIndex) -> CFTypeRef;
    #[cfg(any(target_os = "watchos", test))]
    fn CFDictionaryGetTypeID() -> usize;
    #[cfg(any(target_os = "watchos", test))]
    fn CFDictionaryGetCount(value: CFTypeRef) -> CFIndex;
    #[cfg(any(target_os = "watchos", test))]
    fn CFDictionaryGetKeysAndValues(value: CFTypeRef, keys: *mut CFTypeRef, values: *mut CFTypeRef);
    #[cfg(any(target_os = "watchos", test))]
    fn CFArrayGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(value: CFTypeRef) -> u8;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecClass: CFTypeRef;
    static kSecClassGenericPassword: CFTypeRef;
    static kSecAttrService: CFTypeRef;
    static kSecAttrAccount: CFTypeRef;
    static kSecUseDataProtectionKeychain: CFTypeRef;
    fn SecItemDelete(query: CFTypeRef) -> i32;
}

/// A non-empty string value from the main bundle's `Info.plist`.
fn bundle_string(bundle: CFTypeRef, key: &str) -> Option<String> {
    let key = cf_string(key)?;
    // SAFETY: `bundle` is the process-lifetime main bundle; `key.0` is a live CFString.
    let value = unsafe { CFBundleGetValueForInfoDictionaryKey(bundle, key.0) };
    rust_string(value).filter(|s| !s.is_empty())
}

/// A boolean `true` value from the main bundle's `Info.plist`.
fn bundle_bool(bundle: CFTypeRef, key: &str) -> bool {
    let Some(key) = cf_string(key) else {
        return false;
    };
    // SAFETY: `bundle` is the process-lifetime main bundle; `key.0` is a live CFString.
    let value = unsafe { CFBundleGetValueForInfoDictionaryKey(bundle, key.0) };
    !value.is_null()
        && unsafe { CFGetTypeID(value) == CFBooleanGetTypeID() && CFBooleanGetValue(value) != 0 }
}

/// The signed bundle's install identity (LLP 1211.001 D1): `CFBundleIdentifier`
/// on an app bundle (`CFBundlePackageType == "APPL"`, non-watch), and
/// `ExactAppIdentifier` on extensions and watch targets so they resolve to
/// their containing app. Bare executables (such as `cargo test` and macOS
/// `xctest`) have no `"APPL"` package type and return `None`.
pub(crate) fn bundle_install_id() -> Option<String> {
    // SAFETY: the main bundle lives for the duration of the process.
    let bundle = unsafe { CFBundleGetMainBundle() };
    if bundle.is_null() {
        return None;
    }
    if cfg!(target_os = "watchos")
        || bundle_bool(bundle, "WKApplication")
        || bundle_string(bundle, "CFBundlePackageType").as_deref() != Some("APPL")
    {
        return bundle_string(bundle, "ExactAppIdentifier");
    }
    // SAFETY: `bundle` is the live main bundle; `CFBundleGetIdentifier` returns a borrowed CFString.
    rust_string(unsafe { CFBundleGetIdentifier(bundle) }).filter(|s| !s.is_empty())
}

/// Read the signed main bundle's property, including in a widget process.
#[cfg(any(target_os = "watchos", test))]
pub(crate) fn bundle_value(key: &str) -> serde_json::Value {
    let Some(key) = cf_string(key) else {
        return serde_json::Value::Null;
    };
    // SAFETY: the main bundle owns its property graph for the process lifetime.
    unsafe {
        json_value(CFBundleGetValueForInfoDictionaryKey(
            CFBundleGetMainBundle(),
            key.0,
        ))
    }
}

#[cfg(any(target_os = "watchos", test))]
unsafe fn json_value(value: CFTypeRef) -> serde_json::Value {
    use serde_json::{json, Value};
    if value.is_null() {
        return Value::Null;
    }
    // SAFETY: every recursive value is borrowed from this live property graph;
    // type IDs guard each cast and counts size both dictionary buffers.
    unsafe {
        let ty = CFGetTypeID(value);
        if ty == CFStringGetTypeID() {
            return json!(rust_string(value));
        }
        if ty == CFBooleanGetTypeID() {
            return json!(CFBooleanGetValue(value) != 0);
        }
        if ty == CFArrayGetTypeID() {
            return Value::Array(
                (0..CFArrayGetCount(value))
                    .map(|i| json_value(CFArrayGetValueAtIndex(value, i)))
                    .collect(),
            );
        }
        if ty == CFDictionaryGetTypeID() {
            let count = CFDictionaryGetCount(value) as usize;
            let mut keys = vec![std::ptr::null(); count];
            let mut values = vec![std::ptr::null(); count];
            CFDictionaryGetKeysAndValues(value, keys.as_mut_ptr(), values.as_mut_ptr());
            return Value::Object(
                keys.into_iter()
                    .zip(values)
                    .filter_map(|(k, v)| Some((rust_string(k)?, json_value(v))))
                    .collect(),
            );
        }
        Value::Null
    }
}

/// An owned CoreFoundation object, released when dropped.
struct Owned(CFTypeRef);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a non-null object this value owns (a Create or
        // Copy result), released once.
        unsafe { CFRelease(self.0) }
    }
}

fn cf_string(text: &str) -> Option<Owned> {
    // SAFETY: the bytes are valid UTF-8 of the given length; a null
    // allocator is the default one.
    let s = unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            text.as_ptr(),
            text.len() as CFIndex,
            UTF8,
            0,
        )
    };
    (!s.is_null()).then_some(Owned(s))
}

/// `value` as Rust text, when it is a CFString.
fn rust_string(value: CFTypeRef) -> Option<String> {
    // SAFETY: `value` is a live CF object the caller holds; its type is
    // checked before it is read as a string, and the buffer is sized by a
    // first measuring call.
    unsafe {
        if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
            return None;
        }
        let range = CFRange {
            location: 0,
            length: CFStringGetLength(value),
        };
        let mut used: CFIndex = 0;
        CFStringGetBytes(value, range, UTF8, 0, 0, std::ptr::null_mut(), 0, &mut used);
        let mut buffer = vec![0u8; used as usize];
        let range = CFRange {
            location: 0,
            length: CFStringGetLength(value),
        };
        CFStringGetBytes(
            value,
            range,
            UTF8,
            0,
            0,
            buffer.as_mut_ptr(),
            used,
            &mut used,
        );
        buffer.truncate(used as usize);
        String::from_utf8(buffer).ok()
    }
}

/// Every `(key, value)` of domain `app` whose key starts with `prefix` and
/// whose value is a string.
pub fn read(app: &str, prefix: &str) -> Vec<(String, String)> {
    let Some(domain) = cf_string(app) else {
        return Vec::new();
    };
    // SAFETY: the domain is a live CFString; the two constants are
    // CoreFoundation's; the key list, when not null, is owned here.
    let keys = unsafe {
        CFPreferencesCopyKeyList(domain.0, kCFPreferencesCurrentUser, kCFPreferencesAnyHost)
    };
    if keys.is_null() {
        return Vec::new();
    }
    let keys = Owned(keys);
    // SAFETY: `keys` is a live CFArray of CFStrings.
    let count = unsafe { CFArrayGetCount(keys.0) };
    let mut out = Vec::new();
    for i in 0..count {
        // SAFETY: `i` is within the array; the element is borrowed from it.
        let key = unsafe { CFArrayGetValueAtIndex(keys.0, i) };
        let Some(name) = rust_string(key).filter(|k| k.starts_with(prefix)) else {
            continue;
        };
        // SAFETY: both are live CFStrings; the result, when not null, is owned.
        let value = unsafe { CFPreferencesCopyAppValue(key, domain.0) };
        if value.is_null() {
            continue;
        }
        let value = Owned(value);
        if let Some(text) = rust_string(value.0) {
            out.push((name, text));
        }
    }
    out
}

/// Set `key` in domain `app` to `value`, or remove it, and hand the
/// domain to the preferences daemon, which writes it to disk.
pub fn write(app: &str, key: &str, value: Option<&str>) -> Result<(), String> {
    let (Some(domain), Some(name)) = (cf_string(app), cf_string(key)) else {
        return Err(format!("{key}: not a preference name"));
    };
    let value = match value {
        Some(text) => Some(cf_string(text).ok_or_else(|| format!("{key}: not text"))?),
        None => None,
    };
    let raw = value.as_ref().map_or(std::ptr::null(), |v| v.0);
    // SAFETY: the key and domain are live CFStrings; a null value removes the key.
    let synced = unsafe {
        CFPreferencesSetAppValue(name.0, raw, domain.0);
        CFPreferencesAppSynchronize(domain.0)
    };
    if synced == 0 {
        return Err(format!(
            "{key}: the preferences of {app} could not be saved"
        ));
    }
    Ok(())
}

#[link(name = "Foundation", kind = "framework")]
extern "C" {}

#[link(name = "objc", kind = "dylib")]
extern "C" {
    fn objc_getClass(name: *const std::ffi::c_char) -> *const c_void;
    fn sel_registerName(name: *const std::ffi::c_char) -> *const c_void;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// App Group container resolved from the main bundle's `Info.plist` without
/// mutating process `environ`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BundleAppGroup {
    pub(crate) root: std::path::PathBuf,
    pub(crate) app_id: String,
    pub(crate) writer: bool,
}

enum CachedBundleGroup {
    /// Main bundle lacks `ExactAppIdentifier` or `ExactAppGroup` (immutable).
    Absent,
    Resolved(BundleAppGroup),
}

struct AutoreleasePool(*mut c_void);
impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        // SAFETY: `self.0` was returned by `objc_autoreleasePoolPush` on this thread.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

fn container_url_path(group: &str) -> Option<std::path::PathBuf> {
    let group_cf = cf_string(group)?;
    // SAFETY: runs inside a thread-local autorelease pool; `NSFileManager` and both
    // selectors are standard Foundation APIs, `objc_msgSend` is cast to the exact
    // C signature for each call, and `CFURLCopyFileSystemPath` returns an owned CFString.
    unsafe {
        let _pool = AutoreleasePool(objc_autoreleasePoolPush());
        let cls = objc_getClass(c"NSFileManager".as_ptr());
        if cls.is_null() {
            return None;
        }
        let send0: unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let send1: unsafe extern "C" fn(*const c_void, *const c_void, CFTypeRef) -> CFTypeRef =
            std::mem::transmute(objc_msgSend as *const c_void);
        let manager = send0(cls, sel_registerName(c"defaultManager".as_ptr()));
        if manager.is_null() {
            return None;
        }
        let url = send1(
            manager,
            sel_registerName(c"containerURLForSecurityApplicationGroupIdentifier:".as_ptr()),
            group_cf.0,
        );
        if url.is_null() {
            return None;
        }
        let path_cf = CFURLCopyFileSystemPath(url, 0);
        if path_cf.is_null() {
            return None;
        }
        let path_cf = Owned(path_cf);
        rust_string(path_cf.0)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
    }
}

/// Resolve and cache the main bundle's App Group configuration (`ExactAppIdentifier`,
/// `ExactAppGroup`, and `ExactWidgetKinds`). Missing `Info.plist` keys are cached
/// permanently; a transient `nil` container URL (such as before unlock) is retried
/// on a later call without touching `environ`.
pub(crate) fn bundle_app_group() -> Option<BundleAppGroup> {
    static CACHE: std::sync::Mutex<Option<CachedBundleGroup>> = std::sync::Mutex::new(None);
    if let Some(cached) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return match cached {
            CachedBundleGroup::Absent => None,
            CachedBundleGroup::Resolved(group) => Some(group.clone()),
        };
    }
    // SAFETY: the main bundle lives for the duration of the process.
    let bundle = unsafe { CFBundleGetMainBundle() };
    if bundle.is_null() {
        *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedBundleGroup::Absent);
        return None;
    }
    let (Some(app_id), Some(group_id)) = (
        bundle_string(bundle, "ExactAppIdentifier"),
        bundle_string(bundle, "ExactAppGroup"),
    ) else {
        *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedBundleGroup::Absent);
        return None;
    };
    let writer = cf_string("ExactWidgetKinds")
        .map(|key| {
            // SAFETY: `bundle` is the live main bundle and `key.0` is a live CFString.
            !unsafe { CFBundleGetValueForInfoDictionaryKey(bundle, key.0) }.is_null()
        })
        .unwrap_or(false);
    let root = container_url_path(&group_id)?;
    let resolved = BundleAppGroup {
        root,
        app_id,
        writer,
    };
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(CachedBundleGroup::Resolved(resolved.clone()));
    Some(resolved)
}

/// Delete one generic-password item from the data-protection Keychain unread.
/// Returns `true` when deleted or already absent (`errSecSuccess` / `errSecItemNotFound`).
pub(crate) fn delete_data_protection_item(service: &str, account: &str) -> bool {
    const ERR_SEC_SUCCESS: i32 = 0;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    let (Some(service), Some(account)) = (cf_string(service), cf_string(account)) else {
        return false;
    };
    // SAFETY: keys and values are valid CFTypeRefs for the call; `CFDictionaryCreate`
    // retains them and returns an owned CFDictionaryRef released on drop.
    unsafe {
        let keys = [
            kSecClass,
            kSecAttrService,
            kSecAttrAccount,
            kSecUseDataProtectionKeychain,
        ];
        let values = [
            kSecClassGenericPassword,
            service.0,
            account.0,
            kCFBooleanTrue,
        ];
        let query = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as CFIndex,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        );
        if query.is_null() {
            return false;
        }
        let query = Owned(query);
        matches!(
            SecItemDelete(query.0),
            ERR_SEC_SUCCESS | ERR_SEC_ITEM_NOT_FOUND
        )
    }
}
