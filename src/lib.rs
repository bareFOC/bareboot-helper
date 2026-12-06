//! Transport-agnostic application-side BareBoot client library.
//!
//! Depends only on `bareboot-protocol` (the single source of truth for the
//! wire mailbox and constants). Trigger decoders are pure functions the
//! application feeds with frames from whichever transport it runs; entry
//! goes through the platform [`BootloaderHandoff`] implementation and
//! boot-guard completion through [`BootGuard`]. No bus I/O, no reset, no
//! allocation live here — those stay in the HAL.
//!
//! Source contract: `bareBoot/docs/handsfree-app-updates.md`.

#![no_std]

#[cfg(test)]
mod tests;

/// Wire-format definitions re-exported from `bareboot-protocol` (single
/// source of truth): mailbox struct, magic tokens, bus-type encodings.
pub use bareboot_protocol::{
    SoftResetMailbox, BAREBOOT_MAGIC, CAN_ADMIN_REBOOT_ID, CAN_CMD_REBOOT,
    I2C_CMD_ENTER_BOOTLOADER, REQUEST_APP, REQUEST_BOOTLOADER, REQUEST_CANBOOT,
    REQUEST_START_APP, SERIAL_BL_REQ,
};

/// `SoftResetMailbox.bus_type` encoding for an I2C host bus (protocol value).
pub const BUS_TYPE_I2C: u8 = SoftResetMailbox::BUS_TYPE_I2C;
/// `SoftResetMailbox.bus_type` encoding for an I3C host bus (protocol value).
pub const BUS_TYPE_I3C: u8 = SoftResetMailbox::BUS_TYPE_I3C;
/// `SoftResetMailbox.bus_type` encoding for a CAN host bus (protocol value).
pub const BUS_TYPE_CAN: u8 = SoftResetMailbox::BUS_TYPE_CAN;
/// `SoftResetMailbox.bus_type` encoding for a UART host bus (protocol value).
pub const BUS_TYPE_UART: u8 = SoftResetMailbox::BUS_TYPE_UART;
/// `SoftResetMailbox.bus_type` encoding for a USB host bus (protocol value).
pub const BUS_TYPE_USB: u8 = SoftResetMailbox::BUS_TYPE_USB;

// ---------------------------------------------------------------------------
// Wire constants (doc sections 2 and 3, plus bareboot-protocol).
// ---------------------------------------------------------------------------










/// 8-byte SPI sync sequence shifted in while CS_N is asserted.
///
/// Source: `docs/handsfree-app-updates.md` section 3.5.
pub const SPI_SYNC: [u8; 8] = [0x5A, 0xA5, 0xF0, 0x59, 0x84, 0xE3, 0xFA, 0x6C];

/// MIPI I3C CCC `RSTACT`, broadcast form.
///
/// Source: `docs/handsfree-app-updates.md` section 3.2.
pub const I3C_CCC_RSTACT_BCAST: u8 = bareboot_protocol::CCC_BCAST_RSTACT;

/// MIPI I3C CCC `RSTACT`, direct form.
///
/// Source: `docs/handsfree-app-updates.md` section 3.2.
pub const I3C_CCC_RSTACT_DIRECT: u8 = bareboot_protocol::CCC_DIRECT_RSTACT;

/// `RSTACT` defining byte selecting "Target System Reset".
///
/// Source: `docs/handsfree-app-updates.md` section 3.2.
pub const I3C_RSTACT_TARGET_RESET: u8 = 0x02;

/// USB vendor control-request `bRequest` (`BAREBOOT_CMD`).
///
/// Source: `docs/handsfree-app-updates.md` section 3.4.3.
pub const USB_VENDOR_BREQUEST: u8 = 0xBB;

/// USB vendor control-request `wValue` (`CMD_ENTER_BOOTLOADER`).
///
/// Source: `docs/handsfree-app-updates.md` section 3.4.3.
pub const USB_CMD_ENTER_BOOTLOADER: u16 = 0x0001;

/// Value written to the BLE `OTA_CONTROL` characteristic to enter BareBoot.
///
/// Source: `docs/handsfree-app-updates.md` section 3.7.
pub const BLE_OTA_CONTROL_WRITE: u8 = 0x01;

/// `bRequest` value of a USB DFU `DFU_DETACH` request.
///
/// Source: `docs/handsfree-app-updates.md` section 3.4.2.
const USB_REQ_DFU_DETACH: u8 = 0x00;

/// Line-coding baud rate used by the CDC ACM "1200-baud touch".
///
/// Source: `docs/handsfree-app-updates.md` section 3.4.1.
const USB_1200_BAUD: u32 = 1200;

/// Lower bound of a valid initial stack pointer (doc section 4.1).
const SRAM_SP_LOW: u32 = 0x2000_0000;

/// Upper bound of a valid initial stack pointer (doc section 4.1).
const SRAM_SP_HIGH: u32 = 0x2008_0000;

// ---------------------------------------------------------------------------
// Bootloader memory layout.
// ---------------------------------------------------------------------------

/// Flash / SRAM layout of a BareBoot-capable target.
///
/// The mailbox is *not* stored here: it is derived at runtime from the
/// bootloader's initial stack pointer so that bootloader layout changes do not
/// require an application change (doc section 6).
///
/// Source: `docs/handsfree-app-updates.md` sections 2, 4.1 and 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootTarget {
    /// Base address of the bootloader slot (vector table, `bl_vectors[0]`).
    pub flash_base: u32,
    /// Base address of the application slot (upper bound for the reset vector).
    pub app_base: u32,
    /// Top of SRAM, used only for the fallback mailbox location.
    pub sram_top: u32,
}

impl BootTarget {
    /// Describe a bootloader slot and its SRAM bounds.
    ///
    /// Source: `docs/handsfree-app-updates.md` sections 2 and 4.1.
    pub const fn new(flash_base: u32, app_base: u32, sram_top: u32) -> Self {
        Self {
            flash_base,
            app_base,
            sram_top,
        }
    }

    /// Address of the cross-reset mailbox: the bootloader's initial SP.
    ///
    /// Reads `flash_base[0]` (`bl_vectors[0]`) volatilely; that value is the
    /// top of the bootloader stack, and the 8-byte token lives just below it.
    ///
    /// # Safety
    ///
    /// The returned address is only meaningful when `flash_base` points at a
    /// real, mapped bootloader vector table. This crate cannot validate that;
    /// the platform supplying [`BootTarget`] must.
    ///
    /// Source: `docs/handsfree-app-updates.md` sections 2, 3.6 and 4.1.
    pub fn mailbox_addr(&self) -> usize {
        // SAFETY: `flash_base` is supplied by the platform as the bootloader
        // vector-table base. This is a single aligned 32-bit volatile read of
        // `bl_vectors[0]`, exactly as specified in doc section 2. The pointer is
        // never dereferenced normally and the read cannot be optimized away.
        unsafe { core::ptr::read_volatile(self.flash_base as *const u32) as usize }
    }

    /// Whether a Katapult/BareBoot-compatible bootloader appears to be present.
    ///
    /// Checks the two vector-table words from doc section 4.1: the initial SP
    /// must lie in `[0x20000000, 0x20080000]` and the reset vector must lie in
    /// `[flash_base, app_base)`.
    ///
    /// # Platform note
    ///
    /// This performs real volatile flash reads. On a host it must not be called
    /// with fabricated addresses; use a fake word buffer via
    /// `is_present_words` instead (that helper is covered by the unit tests).
    ///
    /// Source: `docs/handsfree-app-updates.md` section 4.1.
    pub fn is_present(&self) -> bool {
        // SAFETY: both reads are aligned 32-bit volatile reads of the first two
        // entries of the bootloader vector table at `flash_base`. The platform
        // guarantees `flash_base` is mapped flash and `flash_base + 4` is in
        // bounds. No reference is formed and no mutation occurs.
        unsafe {
            let initial_sp = core::ptr::read_volatile(self.flash_base as *const u32);
            let reset_vec = core::ptr::read_volatile((self.flash_base + 4) as *const u32);
            is_present_words(self.flash_base, self.app_base, initial_sp, reset_vec)
        }
    }

    /// Fallback mailbox address (`sram_top - 8`) for targets without a
    /// discoverable bootloader vector table, such as WCH BLE entry.
    ///
    /// Saturates at zero rather than wrapping if `sram_top < 8`.
    ///
    /// Source: `docs/handsfree-app-updates.md` sections 3.7 and 4.1.
    pub const fn fallback_mailbox_addr(&self) -> usize {
        self.sram_top.saturating_sub(8) as usize
    }
}

/// Pure presence decision shared by [`BootTarget::is_present`] and the tests.
///
/// `initial_sp` is `flash_base[0]` and `reset_vec` is `flash_base[1]` of a fake
/// or real vector table.
const fn is_present_words(flash_base: u32, app_base: u32, initial_sp: u32, reset_vec: u32) -> bool {
    let sp_ok = initial_sp >= SRAM_SP_LOW && initial_sp <= SRAM_SP_HIGH;
    let vec_ok = reset_vec >= flash_base && reset_vec < app_base;
    sp_ok && vec_ok
}

// ---------------------------------------------------------------------------
// Bus trigger decoders. All are pure functions: no MMIO, no allocation.
// ---------------------------------------------------------------------------

/// Decode the I2C target trigger: exactly one byte, `0xF0`.
///
/// A multi-byte write is normal register traffic and must not be consumed.
///
/// Source: `docs/handsfree-app-updates.md` sections 3.1 and 6.
pub fn trigger_i2c(frame: &[u8]) -> bool {
    frame.len() == 1 && frame[0] == I2C_CMD_ENTER_BOOTLOADER
}

/// Decode an I3C CCC `RSTACT` with defining byte `0x02` (target system reset).
///
/// Both the broadcast (`0x2A`) and direct (`0x9A`) CCC forms are accepted.
///
/// Source: `docs/handsfree-app-updates.md` section 3.2.
pub fn trigger_i3c_ccc(ccc: u8, defining: u8) -> bool {
    (ccc == I3C_CCC_RSTACT_BCAST || ccc == I3C_CCC_RSTACT_DIRECT)
        && defining == I3C_RSTACT_TARGET_RESET
}

/// Decode a raw I3C/I2C data byte equal to `0xF0`.
///
/// Source: `docs/handsfree-app-updates.md` sections 3.1 and 3.2.
pub fn trigger_i3c_byte(byte: u8) -> bool {
    byte == I2C_CMD_ENTER_BOOTLOADER
}

/// Decode the CAN admin reboot frame: ID `0x3F0`, `[0x02, uid[6]]`, UID match.
///
/// The payload must be exactly seven bytes.
///
/// Source: `docs/handsfree-app-updates.md` section 3.3.
pub fn trigger_can(id: u32, payload: &[u8], uid: &[u8; 6]) -> bool {
    id == CAN_ADMIN_REBOOT_ID
        && payload.len() == 7
        && payload[0] == CAN_CMD_REBOOT
        && &payload[1..7] == &uid[..]
}

/// Decode the UART in-band request as a substring of `buf`.
///
/// Accepts the magic string anywhere in the buffer so it can coexist with
/// other console traffic.
///
/// Source: `docs/handsfree-app-updates.md` sections 2 and 3.
pub fn trigger_uart(buf: &[u8]) -> bool {
    buf.windows(SERIAL_BL_REQ.len())
        .any(|window| window == SERIAL_BL_REQ)
}

/// Decode the SPI sync sequence as an exact prefix of `frame`.
///
/// Extra bytes after the 8-byte sync are allowed.
///
/// Source: `docs/handsfree-app-updates.md` section 3.5.
pub fn trigger_spi(frame: &[u8]) -> bool {
    frame.starts_with(&SPI_SYNC)
}

/// Decode a USB vendor control transfer (`bRequest = 0xBB`, `wValue = 0x0001`).
///
/// Source: `docs/handsfree-app-updates.md` section 3.4.3.
pub fn trigger_usb_vendor(brequest: u8, wvalue: u16) -> bool {
    brequest == USB_VENDOR_BREQUEST && wvalue == USB_CMD_ENTER_BOOTLOADER
}

/// Decode the USB CDC ACM 1200-baud touch.
///
/// Source: `docs/handsfree-app-updates.md` section 3.4.1.
pub fn trigger_usb_1200_baud(baud: u32) -> bool {
    baud == USB_1200_BAUD
}

/// Decode a USB DFU `DFU_DETACH` request (`bRequest = 0`).
///
/// Source: `docs/handsfree-app-updates.md` section 3.4.2.
pub fn trigger_usb_dfu_detach(brequest: u8) -> bool {
    brequest == USB_REQ_DFU_DETACH
}

/// Decode a BLE `OTA_CONTROL` write of `0x01`.
///
/// Source: `docs/handsfree-app-updates.md` section 3.7.
pub fn trigger_ble_ctrl(value: u8) -> bool {
    value == BLE_OTA_CONTROL_WRITE
}

// ---------------------------------------------------------------------------
// Mailbox cookie access. The caller owns interrupt masking and the reset.
// ---------------------------------------------------------------------------

/// Write [`REQUEST_BOOTLOADER`] to the mailbox derived from `target`.
///
/// The caller must disable interrupts, perform a system reset immediately
/// after this call, and keep the target SRAM powered through that reset. This
/// function deliberately does neither: architecture reset lives in the HAL.
///
/// Source: `docs/handsfree-app-updates.md` sections 2, 3.6 and 4.1.
///
/// # Safety
///
/// `target.mailbox_addr()` must resolve to a valid, 8-byte-aligned, preserved
/// SRAM location (the bootloader initial SP is naturally 8-byte aligned). The
/// write is volatile so it survives until the reset without being optimized
/// away; a compiler fence orders it before the caller's reset sequence.
pub fn write_cookie(target: &BootTarget) {
    // SAFETY: the platform supplied `target` and guarantees its `flash_base`
    // is a mapped bootloader vector table. The resulting mailbox is the
    // bootloader's initial SP, an aligned 64-bit SRAM slot reserved across
    // reset by the bootloader (doc section 2). A single aligned volatile write
    // is sound; no reference is formed and no aliasing invariant is broken.
    unsafe {
        let mailbox = target.mailbox_addr() as *mut u64;
        core::ptr::write_volatile(mailbox, REQUEST_BOOTLOADER);
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    }
}


/// Bootloader entry was refused by a checked request: no compatible
/// BareBoot/Katapult bootloader appears present at the configured target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotPresent;

// ---------------------------------------------------------------------------
// Platform traits (implemented by HAL crates).
// ---------------------------------------------------------------------------

/// Bootloader entry policy supplied by the platform HAL.
///
/// Implementations perform the arch-specific disarm (motor drivers into
/// high-impedance coast, gate-driver sleep low), mailbox + cookie writes,
/// cache maintenance and the system reset request. The helper calls
/// `set_active_bus` before entry when a bus was recorded.
pub trait BootloaderHandoff {
    /// Perform safety disarm and enter the bootloader. Never returns.
    fn enter_bootloader(&mut self) -> !;

    /// Checked entry: enter only when a compatible bootloader is verified
    /// present; otherwise return [`NotPresent`] (no reset performed).
    ///
    /// The default implementation cannot verify presence and returns
    /// `Err(NotPresent)`; HALs with a presence check override it.
    fn enter_bootloader_checked(&mut self) -> Result<(), NotPresent> {
        Err(NotPresent)
    }

    /// Record the active communication bus metadata before resetting into
    /// BareBoot, so the bootloader can answer host queries on the same bus.
    ///
    /// `bus_type` is a protocol `BUS_TYPE_*` encoding (`BUS_TYPE_I2C` = 0,
    /// `BUS_TYPE_I3C` = 1, `BUS_TYPE_CAN` = 2, `BUS_TYPE_UART` = 3,
    /// `BUS_TYPE_USB` = 4); `node_id` is the dynamic address assigned by
    /// the host. Default is a no-op for platforms without a
    /// dynamic-address bus.
    fn set_active_bus(&mut self, _bus_type: u8, _node_id: u8) {}
}

/// Clears the platform boot-loop guard once startup is healthy.
///
/// Implemented by each HAL's watchdog type (forwarding to its existing
/// guard-clear) so the helper needs no dependency on any concrete
/// watchdog trait.
pub trait BootGuard {
    /// Clear the boot-loop guard attempt counter.
    fn clear_boot_guard(&mut self);
}

/// Transport-agnostic application-side BareBoot helper.
///
/// The helper is deliberately **not configured for any one transport**:
/// it records the active `(bus_type, node_id)` pair the bootloader should
/// adopt after reset (any [`BUS_TYPE_*`] encoding), exposes the pure
/// per-transport trigger decoders for whichever bus the application
/// actually runs, and drives entry through the platform
/// [`BootloaderHandoff`](BootloaderHandoff)
/// implementation. The same helper object therefore works unchanged
/// whether the host bus is I2C, I3C, CAN, UART, USB or BLE — only the
/// decoder the application calls on inbound traffic differs.
///
/// Typical app wiring (transport-independent):
/// 1. `let mut boot = BareBootHelper::new(target);`
/// 2. `boot.set_active_bus(BUS_TYPE_I2C, node_id);` once the bus address
///    is resolved (re-call if it changes, e.g. after dynamic assignment).
/// 3. On inbound traffic: `if boot.triggered_i2c(frame) { boot.enter(&mut handoff) }`
///    (or the decoder matching the app's transport).
/// 4. After healthy init: `boot.healthy_start_completed(&mut watchdog);`
/// 5. Crash paths never use the helper directly — the panic/HardFault
///    handlers call the HAL failsafe recovery, which shares the same
///    mailbox + reset sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BareBootHelper {
    target: BootTarget,
    active_bus: Option<(u8, u8)>,
}

impl BareBootHelper {
    /// Create a helper for the given bootloader layout. No bus is recorded
    /// until [`BareBootHelper::set_active_bus`] is called.
    pub const fn new(target: BootTarget) -> Self {
        Self {
            target,
            active_bus: None,
        }
    }

    /// Record the active `(bus_type, node_id)` the bootloader should adopt
    /// after reset. `bus_type` is a [`BUS_TYPE_*`] encoding; the pair is
    /// forwarded to the handoff at entry time (not held by the HAL in
    /// between), so the helper stays transport-agnostic.
    pub fn set_active_bus(&mut self, bus_type: u8, node_id: u8) -> &mut Self {
        self.active_bus = Some((bus_type, node_id));
        self
    }

    /// The recorded `(bus_type, node_id)`, if any.
    pub fn active_bus(&self) -> Option<(u8, u8)> {
        self.active_bus
    }

    /// The bootloader layout this helper was configured with.
    pub fn target(&self) -> BootTarget {
        self.target
    }

    /// Whether a compatible bootloader appears present (volatile flash
    /// reads via [`BootTarget::is_present`]; never call with fabricated
    /// addresses on a host).
    pub fn is_present(&self) -> bool {
        self.target.is_present()
    }

    /// I2C single-byte `0xF0` strobe check — see [`trigger_i2c`].
    pub fn triggered_i2c(&self, frame: &[u8]) -> bool {
        trigger_i2c(frame)
    }

    /// I3C CCC `RSTACT` check — see [`trigger_i3c_ccc`].
    pub fn triggered_i3c_ccc(&self, ccc: u8, defining: u8) -> bool {
        trigger_i3c_ccc(ccc, defining)
    }

    /// Raw `0xF0` byte check (legacy I3C data) — see [`trigger_i3c_byte`].
    pub fn triggered_i3c_byte(&self, byte: u8) -> bool {
        trigger_i3c_byte(byte)
    }

    /// CAN admin reboot check — see [`trigger_can`].
    pub fn triggered_can(&self, id: u32, payload: &[u8], uid: &[u8; 6]) -> bool {
        trigger_can(id, payload, uid)
    }

    /// UART in-band magic check — see [`trigger_uart`].
    pub fn triggered_uart(&self, buf: &[u8]) -> bool {
        trigger_uart(buf)
    }

    /// SPI sync-prefix check — see [`trigger_spi`].
    pub fn triggered_spi(&self, frame: &[u8]) -> bool {
        trigger_spi(frame)
    }

    /// USB vendor-control check — see [`trigger_usb_vendor`].
    pub fn triggered_usb_vendor(&self, brequest: u8, wvalue: u16) -> bool {
        trigger_usb_vendor(brequest, wvalue)
    }

    /// USB CDC 1200-baud-touch check — see [`trigger_usb_1200_baud`].
    pub fn triggered_usb_1200_baud(&self, baud: u32) -> bool {
        trigger_usb_1200_baud(baud)
    }

    /// USB DFU detach check — see [`trigger_usb_dfu_detach`].
    pub fn triggered_usb_dfu_detach(&self, brequest: u8) -> bool {
        trigger_usb_dfu_detach(brequest)
    }

    /// BLE OTA-control check — see [`trigger_ble_ctrl`].
    pub fn triggered_ble_ctrl(&self, value: u8) -> bool {
        trigger_ble_ctrl(value)
    }

    /// Enter the bootloader through `handoff`. Records the active bus on
    /// the handoff first (if any), then performs the platform disarm +
    /// mailbox + reset sequence. Never returns. Use when bootloader
    /// presence is guaranteed (production units flashed with BareBoot).
    pub fn enter(&self, handoff: &mut impl BootloaderHandoff) -> ! {
        if let Some((bus_type, node_id)) = self.active_bus {
            handoff.set_active_bus(bus_type, node_id);
        }
        handoff.enter_bootloader()
    }

    /// Checked entry: refuses (returns [`NotPresent`]) when the platform
    /// handoff cannot verify a compatible bootloader, instead of
    /// resetting. Use for apps that may run standalone without BareBoot.
    pub fn enter_checked(
        &self,
        handoff: &mut impl BootloaderHandoff,
    ) -> Result<(), NotPresent> {
        if let Some((bus_type, node_id)) = self.active_bus {
            handoff.set_active_bus(bus_type, node_id);
        }
        handoff.enter_bootloader_checked()
    }

    /// Mark startup healthy: clears the boot-loop guard so a later crash
    /// is not mistaken for a boot loop. Call once init has completed
    /// (bus target armed, control loop about to run).
    pub fn healthy_start_completed(&self, watchdog: &mut impl BootGuard) {
        watchdog.clear_boot_guard();
    }
}

/// Clear the mailbox cookie to zero (e.g. to cancel a pending request).
///
/// Uses the same address derivation and volatility guarantees as
/// [`write_cookie`]; the caller still owns interrupt masking and reset.
///
/// Source: `docs/handsfree-app-updates.md` section 2 (bootloader clears token).
pub fn clear_cookie(target: &BootTarget) {
    // SAFETY: identical reasoning to `write_cookie`: aligned, preserved SRAM
    // slot derived from the bootloader initial SP, written exactly once via a
    // volatile 64-bit store, followed by a compiler fence.
    unsafe {
        let mailbox = target.mailbox_addr() as *mut u64;
        core::ptr::write_volatile(mailbox, 0u64);
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    }
}
