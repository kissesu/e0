use super::*;

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn e0_power_ac() -> i32;
    fn e0_phone_power(id: *mut u32, acquire: i32) -> i32;
    fn e0_system_watch(
        network: i32,
        state: *const std::ffi::c_void,
        event: extern "C" fn(*const std::ffi::c_void, i32) -> i32,
    ) -> i32;
}

#[cfg(target_os = "macos")]
pub(super) fn watch(app: &http::App) {
    use std::{
        ffi::c_void,
        sync::{Weak, atomic::AtomicBool},
    };
    struct Monitor {
        rt: Weak<Runtime>,
        sleeping: Weak<AtomicBool>,
    }
    extern "C" fn event(state: *const c_void, kind: i32) -> i32 {
        // 回调只在下方的同步运行循环内使用该栈变量，退出前已解除登记。
        let m = unsafe { &*state.cast::<Monitor>() };
        let (Some(rt), Some(sleeping)) = (m.rt.upgrade(), m.sleeping.upgrade()) else {
            return 0;
        };
        if kind != 0 {
            sleeping.store(kind == 1, Ordering::Release);
            rt.phone.changed.notify_waiters();
        } else if let Ok(mut state) = rt.phone.state.try_lock()
            && let Some(server) = state.server.as_mut()
            && Arc::ptr_eq(&server.app.sleeping, &sleeping)
            && let Err(e) = server.power.sync(server.enabled)
        {
            state.error = e.to_string();
        }
        i32::from(!rt.stopping.load(Ordering::Acquire))
    }
    let state = Monitor {
        rt: app.rt.clone(),
        sleeping: Arc::downgrade(&app.sleeping),
    };
    thread::spawn(move || {
        if unsafe { e0_system_watch(0, std::ptr::from_ref(&state).cast(), event) } != 0 {
            eprintln!("无法订阅系统睡眠通知");
        }
    });
}

#[derive(Default)]
pub(super) struct Power(u32);

impl Power {
    pub fn held(&self) -> bool {
        self.0 != 0
    }
    pub fn sync(&mut self, enabled: bool) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            // 只借用本进程的断言号，电源快照由 IOKit 辅助函数成对取得和释放。
            let ac = if enabled { unsafe { e0_power_ac() } } else { 0 };
            self.set(enabled, ac == 1)?;
            ensure!(ac >= 0, "无法读取 Mac 电源状态");
        }
        Ok(())
    }
    pub(super) fn set(&mut self, enabled: bool, on_ac: bool) -> Result<()> {
        let active = enabled && on_ac;
        if active == self.held() {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        {
            // 指针指向当前实例独占的 IOPMAssertionID，不跨调用保留。
            let result = unsafe { e0_phone_power(&mut self.0, i32::from(active)) };
            ensure!(result == 0, "更新电源断言失败（{result}）");
            if !active {
                self.0 = 0
            }
        }
        Ok(())
    }
}
impl Drop for Power {
    fn drop(&mut self) {
        if let Err(e) = self.set(false, false) {
            eprintln!("{e}")
        }
    }
}
