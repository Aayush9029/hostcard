use super::{Login, entry};
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr;

type Asl = *mut c_void;
unsafe extern "C" {
    fn asl_new(kind: u32) -> Asl;
    fn asl_set_query(msg: Asl, key: *const c_char, val: *const c_char, op: u32) -> i32;
    fn asl_append(list: Asl, msg: Asl);
    fn asl_release(obj: Asl);
    fn asl_match(
        data: Asl,
        query: Asl,
        last: &mut usize,
        start: usize,
        count: usize,
        timeout: u32,
        direction: i32,
    ) -> Asl;
    fn asl_next(list: Asl) -> Asl;
    fn asl_get(msg: Asl, key: *const c_char) -> *const c_char;
}

pub(super) fn previous(user: &str, tty: &str) -> Option<Login> {
    let user = CString::new(user).ok()?;
    let mut skip = !tty.is_empty();
    let mut found = None;
    // Darwin's getutxent_wtmp materializes the entire ASL history. Bound the same query instead.
    unsafe {
        let query = asl_new(1);
        if query.is_null() {
            return None;
        }
        let list = asl_new(2);
        if list.is_null() {
            asl_release(query);
            return None;
        }
        asl_set_query(
            query,
            c"Facility".as_ptr(),
            c"com.apple.system.lastlog".as_ptr(),
            1,
        );
        asl_set_query(query, c"ut_user".as_ptr(), user.as_ptr(), 1);
        asl_set_query(query, c"ut_host".as_ptr(), ptr::null(), 7);
        asl_append(list, query);
        asl_release(query);
        let results = asl_match(ptr::null_mut(), list, &mut 0, usize::MAX, 4, 65_000, -1);
        asl_release(list);
        if results.is_null() {
            return None;
        }
        loop {
            let msg = asl_next(results);
            if msg.is_null() {
                break;
            }
            let value = |key: &CStr| {
                let raw = asl_get(msg, key.as_ptr());
                if raw.is_null() {
                    ""
                } else {
                    CStr::from_ptr(raw).to_str().unwrap_or_default()
                }
            };
            if skip && value(c"ut_line").trim_start_matches("/dev/") == tty {
                skip = false;
                continue;
            }
            if let Ok(secs) = value(c"ut_tv.tv_sec").parse()
                && let Some(login) = entry(secs, value(c"ut_host"))
            {
                found = Some(login);
                break;
            }
        }
        asl_release(results);
    }
    found
}
