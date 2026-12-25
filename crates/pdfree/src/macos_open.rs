//! Finder, Dock, and `open` deliver PDFs as Apple Events. Winit already owns
//! `NSApplication`'s delegate, so PDFree adds the open-document methods to that
//! class instead of replacing it.

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::sel;
use objc2_app_kit::{NSApplication, NSApplicationDelegateReply};
use objc2_foundation::{MainThreadMarker, NSArray, NSString, NSURL};
use std::cell::RefCell;
use std::ffi::CString;
use std::path::PathBuf;

thread_local! {
    static PENDING: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static INSTALLED: RefCell<bool> = const { RefCell::new(false) };
}

fn queue_path(path: PathBuf) {
    PENDING.with(|pending| pending.borrow_mut().push(path));
}

pub(super) fn take_pending() -> Vec<PathBuf> {
    PENDING.with(|pending| std::mem::take(&mut *pending.borrow_mut()))
}

pub(super) fn same_path(left: &std::path::Path, right: &std::path::Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

extern "C" fn open_urls(_this: &AnyObject, _cmd: Sel, _app: &NSApplication, urls: &NSArray<NSURL>) {
    for url in urls.to_vec() {
        if url.isFileURL()
            && let Some(path) = url.to_file_path()
        {
            queue_path(path);
        }
    }
}

extern "C" fn open_file(
    _this: &AnyObject,
    _cmd: Sel,
    app: &NSApplication,
    filename: &NSString,
) -> Bool {
    queue_path(PathBuf::from(filename.to_string()));
    app.replyToOpenOrPrint(NSApplicationDelegateReply::Success);
    Bool::YES
}

extern "C" fn open_files(
    _this: &AnyObject,
    _cmd: Sel,
    app: &NSApplication,
    filenames: &NSArray<NSString>,
) {
    for filename in filenames.to_vec() {
        queue_path(PathBuf::from(filename.to_string()));
    }
    app.replyToOpenOrPrint(NSApplicationDelegateReply::Success);
}

fn add_method(cls: &AnyClass, selector: Sel, imp: Imp, types: &str) {
    if cls.instance_method(selector).is_some() {
        return;
    }
    let types = CString::new(types).expect("method encoding");
    // SAFETY: The class is Winit's live application delegate. Each IMP uses the
    // matching Objective-C selector signature, and the methods only queue paths.
    unsafe {
        let _ = class_addMethod(
            std::ptr::from_ref(cls).cast_mut(),
            selector,
            imp,
            types.as_ptr(),
        );
    }
}

/// Attach open-document handlers to Winit's application delegate.
///
/// Safe to call more than once. Returns after the methods are present, or when
/// the application object is not ready yet.
pub(super) fn install() {
    if INSTALLED.with(|flag| *flag.borrow()) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else {
        return;
    };
    let object: &AnyObject = (*delegate).as_ref();
    let cls = object.class();
    add_method(
        cls,
        sel!(application:openURLs:),
        unsafe {
            std::mem::transmute::<
                extern "C" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>),
                Imp,
            >(open_urls)
        },
        "v@:@@",
    );
    add_method(
        cls,
        sel!(application:openFile:),
        unsafe {
            std::mem::transmute::<
                extern "C" fn(&AnyObject, Sel, &NSApplication, &NSString) -> Bool,
                Imp,
            >(open_file)
        },
        if cfg!(target_arch = "aarch64") {
            "B@:@@"
        } else {
            "c@:@@"
        },
    );
    add_method(
        cls,
        sel!(application:openFiles:),
        unsafe {
            std::mem::transmute::<
                extern "C" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSString>),
                Imp,
            >(open_files)
        },
        "v@:@@",
    );
    INSTALLED.with(|flag| *flag.borrow_mut() = true);
}
