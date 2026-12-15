//! HTTPS downloads with Windows' own WinINet (system proxy settings, no extra libraries). Only the window goes
//! online (covers and the update check); the collector never does.

/// HTTPS GET. `headers` are extra request headers ("Name: value\r\n" lines, or empty); the body may be at most
/// `max` bytes. Ok(None) = 404/410 (nothing there); Err = offline, too large or another failure.
pub fn get(url: &str, headers: &str, max: usize) -> Result<Option<Vec<u8>>, String> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Networking::WinInet::*;
    let hdr: Vec<u16> = headers.encode_utf16().collect();
    unsafe {
        let net = InternetOpenW(w!("RigPulse"), INTERNET_OPEN_TYPE_PRECONFIG.0, PCWSTR::null(), PCWSTR::null(), 0);
        if net.is_null() {
            return Err("no internet session".into());
        }
        let flags = INTERNET_FLAG_SECURE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE;
        let req = InternetOpenUrlW(net, &HSTRING::from(url), (!hdr.is_empty()).then_some(&hdr[..]), flags, None);
        if req.is_null() {
            let _ = InternetCloseHandle(net);
            return Err("request failed (offline?)".into());
        }
        let (mut status, mut len) = (0u32, 4u32);
        let _ = HttpQueryInfoW(req, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, Some(&mut status as *mut u32 as *mut _), &mut len, None);
        let mut body = Vec::new();
        if status == 200 {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut n = 0u32;
                if InternetReadFile(req, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n).is_err() || body.len() > max {
                    status = 0;
                    break;
                }
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&buf[..n as usize]);
            }
        }
        let _ = InternetCloseHandle(req);
        let _ = InternetCloseHandle(net);
        match status {
            200 => Ok(Some(body)),
            404 | 410 => Ok(None),
            s => Err(format!("HTTP {s}")),
        }
    }
}
