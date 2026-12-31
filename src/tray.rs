use super::*;
use windows::Win32::UI::Shell::*;
pub const MSG_ID: u32 = WM_APP + 20;
pub unsafe fn icon(h: HWND, add: bool) -> bool {
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as _,
        hWnd: h,
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
        uCallbackMessage: MSG_ID,
        ..Default::default()
    };
    if add {
        d.hIcon = HICON(GetClassLongPtrW(h, GCLP_HICON) as _);
        for (a, b) in d.szTip.iter_mut().zip("EhViewer for Windows 11".encode_utf16()) {
            *a = b
        }
    }
    Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &d).as_bool()
}
pub unsafe fn event(h: HWND, l: LPARAM) {
    let choice = match l.0 as u32 {
        WM_LBUTTONUP => 1,
        WM_RBUTTONUP => {
            let Ok(menu) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("打开"));
            let _ = AppendMenuW(menu, MF_STRING, 2, w!("退出"));
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(h);
            let c = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                None,
                h,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);
            c
        }
        _ => 0,
    };
    if choice == 1 {
        let _ = ShowWindow(h, SW_SHOW);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
    if choice == 2 {
        let _ = DestroyWindow(h);
    }
}
