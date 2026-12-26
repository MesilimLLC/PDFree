//! Finder, Dock, and `open` deliver PDFs as Apple Events. Winit already owns
//! `NSApplication`'s delegate, so PDFree adds the open-document and quit methods
//! to that class instead of replacing it.

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::sel;
use objc2_app_kit::{
    NSApplication, NSApplicationDelegateReply, NSApplicationTerminateReply, NSWorkspace,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSString, NSURL};
use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuitPhase {
    Idle,
    Requested,
    Prompting,
}

thread_local! {
    static PENDING: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static NEXT_INSTALL_RETRY: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    static QUIT: Cell<QuitPhase> = const { Cell::new(QuitPhase::Idle) };
    static QUIT_REPLIES: Cell<u8> = const { Cell::new(0) };
}

fn queue_path(path: PathBuf) {
    PENDING.with(|pending| pending.borrow_mut().push(path));
}

pub(super) fn take_pending() -> Vec<PathBuf> {
    PENDING.with(|pending| std::mem::take(&mut *pending.borrow_mut()))
}

pub(super) fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub(super) fn reduced_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

pub(super) fn quit_phase() -> QuitPhase {
    QUIT.with(Cell::get)
}

pub(super) fn mark_quit_prompt() {
    QUIT.with(|phase| phase.set(QuitPhase::Prompting));
}

pub(super) fn reply_quit(allow: bool) {
    let replies = QUIT_REPLIES.with(|count| count.replace(0));
    QUIT.with(|phase| phase.set(QuitPhase::Idle));
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    for _ in 0..replies.max(1) {
        app.replyToApplicationShouldTerminate(allow);
    }
}

fn queue_existing(path: PathBuf) -> bool {
    let is_pdf = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if is_pdf && path.is_file() && std::fs::File::open(&path).is_ok() {
        queue_path(path);
        true
    } else {
        false
    }
}

extern "C" fn open_urls(_this: &AnyObject, _cmd: Sel, _app: &NSApplication, urls: &NSArray<NSURL>) {
    for url in urls.to_vec() {
        if url.isFileURL()
            && let Some(path) = url.to_file_path()
        {
            let _ = queue_existing(path);
        }
    }
}

extern "C" fn open_file(
    _this: &AnyObject,
    _cmd: Sel,
    app: &NSApplication,
    filename: &NSString,
) -> Bool {
    if queue_existing(PathBuf::from(filename.to_string())) {
        app.replyToOpenOrPrint(NSApplicationDelegateReply::Success);
        Bool::YES
    } else {
        app.replyToOpenOrPrint(NSApplicationDelegateReply::Failure);
        Bool::NO
    }
}

extern "C" fn open_files(
    _this: &AnyObject,
    _cmd: Sel,
    app: &NSApplication,
    filenames: &NSArray<NSString>,
) {
    let mut opened = false;
    for filename in filenames.to_vec() {
        opened |= queue_existing(PathBuf::from(filename.to_string()));
    }
    app.replyToOpenOrPrint(if opened {
        NSApplicationDelegateReply::Success
    } else {
        NSApplicationDelegateReply::Failure
    });
}

extern "C" fn should_terminate(
    _this: &AnyObject,
    _cmd: Sel,
    _app: &NSApplication,
) -> NSApplicationTerminateReply {
    // Defer to the UI timer so Command+Q uses the same save prompt as Close.
    QUIT.with(|phase| {
        if phase.get() == QuitPhase::Idle {
            phase.set(QuitPhase::Requested);
        }
    });
    QUIT_REPLIES.with(|count| count.set(count.get().saturating_add(1)));
    NSApplicationTerminateReply::TerminateLater
}

fn add_method(cls: &AnyClass, selector: Sel, imp: Imp, types: &str) -> bool {
    if let Some(method) = cls.instance_method(selector) {
        return std::ptr::fn_addr_eq(method.implementation(), imp);
    }
    let types = CString::new(types).expect("method encoding");
    // SAFETY: The class is Winit's live application delegate. Each IMP uses the
    // matching Objective-C selector signature.
    let added = unsafe {
        class_addMethod(
            std::ptr::from_ref(cls).cast_mut(),
            selector,
            imp,
            types.as_ptr(),
        )
    };
    if !added.as_bool() {
        return false;
    }
    cls.instance_method(selector)
        .is_some_and(|method| std::ptr::fn_addr_eq(method.implementation(), imp))
}

/// Retry a failed installation at a modest rate from the UI timer.
pub(super) fn retry_install() {
    if INSTALLED.get() {
        return;
    }
    let now = std::time::Instant::now();
    if NEXT_INSTALL_RETRY
        .get()
        .is_some_and(|next_retry| now < next_retry)
    {
        return;
    }
    NEXT_INSTALL_RETRY.set(Some(now + std::time::Duration::from_millis(250)));
    install();
}

/// Attach open-document and quit handlers to Winit's application delegate.
///
/// Safe to call more than once. Leaves the install flag unset until every
/// method is present, so a later call can retry.
pub(super) fn install() {
    if INSTALLED.get() {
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
    let urls = add_method(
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
    let file = add_method(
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
    let files = add_method(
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
    let terminate = add_method(
        cls,
        sel!(applicationShouldTerminate:),
        unsafe {
            std::mem::transmute::<
                extern "C" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply,
                Imp,
            >(should_terminate)
        },
        "Q@:@",
    );
    if urls && file && files && terminate {
        INSTALLED.set(true);
    }
}
