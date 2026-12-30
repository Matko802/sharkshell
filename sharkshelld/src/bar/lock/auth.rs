use std::env;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::ptr;
use std::thread;

const PAM_SUCCESS: c_int = 0;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: Option<
        unsafe extern "C" fn(
            c_int,
            *const *const PamMessage,
            *mut *mut PamResponse,
            *mut c_void,
        ) -> c_int,
    >,
    appdata_ptr: *mut c_void,
}

enum PamHandle {}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service_name: *const c_char,
        user: *const c_char,
        pam_conversation: *const PamConv,
        pamh: *mut *mut PamHandle,
    ) -> c_int;
    fn pam_authenticate(pamh: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_acct_mgmt(pamh: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_end(pamh: *mut PamHandle, pam_status: c_int) -> c_int;
}

pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        if bytes.contains(&0) {
            return None;
        }
        Some(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretBytes([redacted])")
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        for byte in self.0.iter_mut() {
            unsafe {
                ptr::write_volatile(byte, 0);
            }
        }
        self.0.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthResult {
    pub attempt_generation: u64,
    pub success: bool,
}

pub struct AuthState {
    next_generation: u64,
    active_generation: Option<u64>,
}

impl Default for AuthState {
    fn default() -> Self {
        Self {
            next_generation: 0,
            active_generation: None,
        }
    }
}

impl AuthState {
    pub fn in_progress(&self) -> bool {
        self.active_generation.is_some()
    }

    pub fn active_generation(&self) -> Option<u64> {
        self.active_generation
    }

    pub fn begin<F>(&mut self, password: SecretBytes, on_result: F) -> Option<u64>
    where
        F: FnOnce(AuthResult) + Send + 'static,
    {
        if self.active_generation.is_some() {
            return None;
        }
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        let generation = self.next_generation;
        self.active_generation = Some(generation);
        let username = resolve_username();
        thread::spawn(move || {
            let success = match username {
                Some(name) => authenticate(&name, &password),
                None => false,
            };
            on_result(AuthResult {
                attempt_generation: generation,
                success,
            });
        });
        Some(generation)
    }

    pub fn accept_result(&mut self, result: &AuthResult) -> Option<bool> {
        if self.active_generation != Some(result.attempt_generation) {
            return None;
        }
        self.active_generation = None;
        Some(result.success)
    }

    pub fn cancel(&mut self) {
        self.active_generation = None;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
    }
}

unsafe fn free_responses(responses: *mut PamResponse, count: usize) {
    if responses.is_null() {
        return;
    }
    for index in 0..count {
        unsafe {
            let response = &mut *responses.add(index);
            if !response.resp.is_null() {
                libc::free(response.resp as *mut c_void);
            }
            response.resp = ptr::null_mut();
        }
    }
    unsafe {
        libc::free(responses as *mut c_void);
    }
}

unsafe extern "C" fn conversation(
    num_msg: c_int,
    msg: *const *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata: *mut c_void,
) -> c_int {
    if resp.is_null() {
        return PAM_CONV_ERR;
    }
    unsafe {
        *resp = ptr::null_mut();
    }
    if num_msg <= 0 || msg.is_null() || appdata.is_null() {
        return PAM_CONV_ERR;
    }
    let count = num_msg as usize;
    let secret = unsafe { &*(appdata as *const SecretBytes) };
    let responses =
        unsafe { libc::calloc(count, std::mem::size_of::<PamResponse>()) as *mut PamResponse };
    if responses.is_null() {
        return PAM_CONV_ERR;
    }
    for index in 0..count {
        let item = unsafe { *msg.add(index) };
        if item.is_null() || unsafe { (*item).msg_style } != PAM_PROMPT_ECHO_OFF {
            unsafe {
                free_responses(responses, count);
            }
            return PAM_CONV_ERR;
        }
        let bytes = secret.as_bytes();
        let buffer = unsafe { libc::malloc(bytes.len() + 1) as *mut u8 };
        if buffer.is_null() {
            unsafe {
                free_responses(responses, count);
            }
            return PAM_CONV_ERR;
        }
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len());
            *buffer.add(bytes.len()) = 0;
            let slot = &mut *responses.add(index);
            slot.resp = buffer as *mut c_char;
            slot.resp_retcode = 0;
        }
    }
    unsafe {
        *resp = responses;
    }
    PAM_SUCCESS
}

fn choose_username(env_user: Option<&str>, passwd_user: Option<&str>) -> String {
    if let Some(value) = env_user {
        if !value.is_empty() {
            return value.to_string();
        }
    }
    passwd_user.unwrap_or("").to_string()
}

fn passwd_username() -> Option<String> {
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_name.is_null() {
            return None;
        }
        Some(CStr::from_ptr((*entry).pw_name).to_string_lossy().into_owned())
    }
}

fn resolve_username() -> Option<String> {
    let env_user = env::var("USER").ok();
    let passwd_user = if env_user.as_deref().map(|v| !v.is_empty()).unwrap_or(false) {
        None
    } else {
        passwd_username()
    };
    let name = choose_username(env_user.as_deref(), passwd_user.as_deref());
    if name.is_empty() { None } else { Some(name) }
}

pub fn username() -> String {
    resolve_username().unwrap_or_default()
}

fn authenticate(username: &str, password: &SecretBytes) -> bool {
    let Ok(user) = CString::new(username) else {
        return false;
    };
    let service = c"login";
    let conversation = PamConv {
        conv: Some(conversation),
        appdata_ptr: password as *const SecretBytes as *mut c_void,
    };
    let mut handle: *mut PamHandle = ptr::null_mut();
    let started = unsafe {
        pam_start(
            service.as_ptr(),
            user.as_ptr(),
            &conversation,
            &mut handle,
        )
    };
    if started != PAM_SUCCESS || handle.is_null() {
        return false;
    }
    let mut status = unsafe { pam_authenticate(handle, 0) };
    if status == PAM_SUCCESS {
        status = unsafe { pam_acct_mgmt(handle, 0) };
    }
    let ended = unsafe { pam_end(handle, status) };
    status == PAM_SUCCESS && ended == PAM_SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free_test_response(resp: *mut PamResponse) {
        unsafe {
            if !resp.is_null() {
                if !(*resp).resp.is_null() {
                    libc::free((*resp).resp as *mut c_void);
                }
                libc::free(resp as *mut c_void);
            }
        }
    }

    #[test]
    fn rejects_embedded_nul_bytes() {
        assert!(SecretBytes::new(b"pass\0word".to_vec()).is_none());
        let secret = SecretBytes::new(b"secret".to_vec()).unwrap();
        assert_eq!(secret.as_bytes(), b"secret");
        assert!(!secret.is_empty());
        assert_eq!(format!("{:?}", secret), "SecretBytes([redacted])");
    }

    #[test]
    fn username_falls_back_when_env_is_empty() {
        assert_eq!(choose_username(Some("alice"), Some("bob")), "alice");
        assert_eq!(choose_username(Some(""), Some("bob")), "bob");
        assert_eq!(choose_username(None, Some("bob")), "bob");
        assert_eq!(choose_username(None, None), "");
        assert!(!username().is_empty());
    }

    #[test]
    fn conversation_responds_to_secret_prompt() {
        let prompt = PamMessage {
            msg_style: PAM_PROMPT_ECHO_OFF,
            msg: c"Password:".as_ptr(),
        };
        let messages = [&prompt as *const PamMessage];
        let secret = SecretBytes::new(b"hunter2".to_vec()).unwrap();
        let mut response: *mut PamResponse = ptr::null_mut();
        let result = unsafe {
            conversation(
                1,
                messages.as_ptr(),
                &mut response,
                &secret as *const SecretBytes as *mut c_void,
            )
        };
        assert_eq!(result, PAM_SUCCESS);
        assert!(!response.is_null());
        let text = unsafe { CStr::from_ptr((*response).resp) };
        assert_eq!(text.to_bytes(), b"hunter2");
        assert_eq!(unsafe { (*response).resp_retcode }, 0);
        free_test_response(response);
    }

    #[test]
    fn conversation_rejects_unsupported_prompts_and_cleans_up() {
        let first = PamMessage {
            msg_style: PAM_PROMPT_ECHO_OFF,
            msg: c"Password:".as_ptr(),
        };
        let second = PamMessage {
            msg_style: 2,
            msg: c"Username:".as_ptr(),
        };
        let messages = [&first as *const PamMessage, &second as *const PamMessage];
        let secret = SecretBytes::new(b"hunter2".to_vec()).unwrap();
        let mut response: *mut PamResponse = ptr::null_mut();
        let result = unsafe {
            conversation(
                2,
                messages.as_ptr(),
                &mut response,
                &secret as *const SecretBytes as *mut c_void,
            )
        };
        assert_eq!(result, PAM_CONV_ERR);
        assert!(response.is_null());

        let unsupported = [&second as *const PamMessage];
        let mut response2: *mut PamResponse = ptr::null_mut();
        let result2 = unsafe {
            conversation(
                1,
                unsupported.as_ptr(),
                &mut response2,
                &secret as *const SecretBytes as *mut c_void,
            )
        };
        assert_eq!(result2, PAM_CONV_ERR);
        assert!(response2.is_null());
    }

    #[test]
    fn stale_generation_results_are_ignored() {
        let mut state = AuthState::default();
        state.active_generation = Some(4);
        assert_eq!(state.active_generation(), Some(4));
        assert!(state.in_progress());
        let stale = AuthResult {
            attempt_generation: 3,
            success: true,
        };
        assert_eq!(state.accept_result(&stale), None);
        assert!(state.in_progress());
        let current = AuthResult {
            attempt_generation: 4,
            success: false,
        };
        assert_eq!(state.accept_result(&current), Some(false));
        assert!(!state.in_progress());
    }

    #[test]
    fn reject_second_attempt_while_active() {
        let mut state = AuthState::default();
        state.active_generation = Some(1);
        let password = SecretBytes::new(b"secret".to_vec()).unwrap();
        assert_eq!(state.begin(password, |_| {}), None);
        assert_eq!(state.active_generation(), Some(1));
    }
}
