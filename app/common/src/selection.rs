//! What is selected in the program the person was in, asked of Windows the way screen readers do (UI Automation). The
//! clipboard is never touched and no keys are sent, so a program that does not answer brings nothing.
//!
//! The capture box does not wait for it: every question has a thread of its own and a limit, and the box is filled when
//! the answer comes. By then the box has the keyboard, so this asks the window that was in front, not what has the focus.

use std::time::{Duration, Instant};

use cb_text::passage::{MOST, Selected};
use futures::channel::oneshot;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCondition, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_TextPatternId,
    UIA_ValuePatternId,
};
use windows::core::{Interface as _, Result};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetClassNameW, GetGUIThreadInfo, GetWindowTextW, GetWindowThreadProcessId,
};

/// How long a program has for its answer.
const LIMIT: Duration = Duration::from_millis(400);
/// A browser makes its page readable only once somebody asks, and needs a moment for it the first time.
const WAKING: Duration = Duration::from_millis(1200);
const AGAIN_AFTER: Duration = Duration::from_millis(120);
/// A page within a page within a page: the PDF viewer of a browser is one.
const DEEPEST: usize = 5;

/// The part of `front` that has the keyboard, as a window. 0 if there is none. Only right while `front` is in front.
#[allow(unsafe_code)]
pub fn focus_of(front: isize) -> isize {
    // SAFETY: the struct is plain data and knows its own size; a handle that is stale makes the calls fail.
    unsafe {
        let thread = GetWindowThreadProcessId(front as _, std::ptr::null_mut());
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as u32;
        if thread != 0 && GetGUIThreadInfo(thread, &mut info) != 0 { info.hwndFocus as isize } else { 0 }
    }
}

/// Asks what is selected in the window `front`, whose part `focus` had the keyboard. The answer is dropped when there is
/// none.
pub fn ask(front: isize, focus: isize) -> oneshot::Receiver<Selected> {
    let (answer, asked) = oneshot::channel();
    let thread = std::thread::Builder::new().name("selection".into()).spawn(move || {
        if let Some(selected) = look(front, focus) {
            answer.send(selected).ok();
        }
    });
    if let Err(e) = thread {
        tracing::warn!(%e, "no thread to ask what is selected");
    }
    asked
}

#[allow(unsafe_code)]
fn look(front: isize, focus: isize) -> Option<Selected> {
    // SAFETY: this thread is new, and every COM object is gone before the matching call below.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return None;
    }
    let started = Instant::now();
    let limit = if is_browser(front) { WAKING } else { LIMIT };
    let found = Asking::new(front, focus, started + limit).ok().and_then(|asking| {
        loop {
            match asking.once() {
                // A password field.
                Err(Secret) => return None,
                // An answer that comes much later would surprise them.
                Ok(Some(found)) => return Some(found).filter(|_| started.elapsed() < limit + LIMIT),
                Ok(None) if started.elapsed() + AGAIN_AFTER < limit => std::thread::sleep(AGAIN_AFTER),
                Ok(None) => return None,
            }
        }
    });
    // SAFETY: matches the call above.
    unsafe { CoUninitialize() };
    // Only how it went: what is selected is nobody else's business, the log's neither.
    tracing::debug!(found = found.is_some(), ms = started.elapsed().as_millis() as u64, "asked what is selected");
    found
}

/// The field with the keyboard is one for a password: nothing of this window is read.
struct Secret;

struct Asking {
    ui: IUIAutomation,
    front: HWND,
    focus: HWND,
    documents: IUIAutomationCondition,
    /// No new question after this.
    until: Instant,
}

impl Asking {
    #[allow(unsafe_code)]
    fn new(front: isize, focus: isize, until: Instant) -> Result<Self> {
        // SAFETY: COM is ready on this thread, and the objects stay on it.
        unsafe {
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(ui) = ui.cast::<IUIAutomation2>() {
                let ms = LIMIT.as_millis() as u32;
                ui.SetConnectionTimeout(ms)?;
                ui.SetTransactionTimeout(ms)?;
                // Asking must not move the keyboard away from the box.
                ui.SetAutoSetFocus(false)?;
            }
            let documents = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_DocumentControlTypeId.0))?;
            Ok(Asking { ui, front: HWND(front as _), focus: HWND(focus as _), documents, until })
        }
    }

    /// The selected text of the part that had the keyboard, or else of the page or document in the window.
    #[allow(unsafe_code)]
    fn once(&self) -> std::result::Result<Option<Selected>, Secret> {
        if !self.focus.is_invalid()
            // SAFETY: a handle that is stale makes the call fail.
            && let Ok(part) = unsafe { self.ui.ElementFromHandle(self.focus) }
        {
            if is_secret(&part) {
                return Err(Secret);
            }
            if let Some(text) = selected_in(&part) {
                return Ok(Some(self.found(text, self.page_around(part))));
            }
        }
        // SAFETY: as above; the elements stay on this thread.
        let Ok(mut inside) = (unsafe { self.ui.ElementFromHandle(self.front) }) else { return Ok(None) };
        let mut page = None;
        for _ in 0..DEEPEST {
            if Instant::now() > self.until {
                break;
            }
            // SAFETY: as above.
            let Ok(document) = (unsafe { inside.FindFirst(TreeScope_Descendants, &self.documents) }) else { break };
            page = page.or_else(|| page_of(&document));
            if let Some(text) = selected_in(&document) {
                return Ok(Some(self.found(text, page)));
            }
            inside = document;
        }
        Ok(None)
    }

    /// The outermost page that `part` is in, which is the one in the address bar.
    #[allow(unsafe_code)]
    fn page_around(&self, part: IUIAutomationElement) -> Option<(String, String)> {
        // SAFETY: the elements stay on this thread.
        let walker = unsafe { self.ui.ControlViewWalker() }.ok()?;
        let mut page = None;
        let mut here = part;
        for _ in 0..40 {
            page = page_of(&here).or(page);
            // SAFETY: as above.
            match unsafe { walker.GetParentElement(&here) } {
                Ok(above) => here = above,
                Err(_) => break,
            }
        }
        page
    }

    fn found(&self, text: String, page: Option<(String, String)>) -> Selected {
        let (title, address) = page.unzip();
        Selected { text, title, window: title_of(self.front.0 as isize), address }
    }
}

/// `false` only when the program says so.
#[allow(unsafe_code)]
fn is_secret(part: &IUIAutomationElement) -> bool {
    // SAFETY: the element stays on this thread.
    unsafe { part.CurrentIsPassword() }.map_or(true, |secret| secret.as_bool())
}

#[allow(unsafe_code)]
fn selected_in(part: &IUIAutomationElement) -> Option<String> {
    if is_secret(part) {
        return None;
    }
    // More than is kept, so that the passage can be cut where a sentence ends.
    let most = MOST as i32 * 2;
    // SAFETY: the objects stay on this thread.
    let parts: Vec<String> = unsafe {
        let text: IUIAutomationTextPattern = part.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let ranges = text.GetSelection().ok()?;
        // Several in Word, or the cells of a table.
        let count = ranges.Length().ok()?.min(20);
        (0..count).filter_map(|i| Some(ranges.GetElement(i).ok()?.GetText(most).ok()?.to_string())).collect()
    };
    Some(parts.join("\n")).filter(|text| !text.trim().is_empty())
}

/// The title and the address of a page, if `part` is one.
#[allow(unsafe_code)]
fn page_of(part: &IUIAutomationElement) -> Option<(String, String)> {
    // SAFETY: the objects stay on this thread.
    unsafe {
        if part.CurrentControlType().ok()? != UIA_DocumentControlTypeId {
            return None;
        }
        let value: IUIAutomationValuePattern = part.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
        let address = value.CurrentValue().ok()?.to_string();
        let is_web = address.starts_with("https://") || address.starts_with("http://");
        is_web.then(|| (part.CurrentName().map(|n| n.to_string()).unwrap_or_default(), address))
    }
}

#[allow(unsafe_code)]
fn title_of(window: isize) -> String {
    let mut text = [0u16; 512];
    // SAFETY: the buffer outlives the call and its length is its own. For a window of another program this reads what
    // Windows knows, so a program that hangs does not hold it up.
    let len = unsafe { GetWindowTextW(window as _, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..len.max(0) as usize])
}

/// Edge, Chrome and every other program built on it, and Firefox.
#[allow(unsafe_code)]
fn is_browser(window: isize) -> bool {
    let mut name = [0u16; 64];
    // SAFETY: the buffer outlives the call and its length is its own.
    let len = unsafe { GetClassNameW(window as _, name.as_mut_ptr(), name.len() as i32) };
    let name = String::from_utf16_lossy(&name[..len.max(0) as usize]);
    name.starts_with("Chrome_WidgetWin") || name == "MozillaWindowClass"
}
