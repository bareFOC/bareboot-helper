//! Transport-agnostic application-side BareBoot client library.
//!
//! Thin re-export shim over `bare-commons` (extract-bare-commons): the
//! canonical definitions of the wire mailbox, boot magic tokens,
//! `BootTarget`, the `BootloaderHandoff` / `BootGuard` traits, the pure
//! per-transport trigger decoders, and `BareBootHelper` now live in
//! `bare-commons::boot`, so application/HAL crates depending on this crate
//! no longer transitively pull in `bareboot-protocol`. Existing
//! `bareboot_helper::*` paths are preserved exactly (same types, same
//! values) for current consumers.
//!
//! No bus I/O, no reset, no allocation live here — those stay in the HAL.
//!
//! Source contract: `bareBoot/docs/handsfree-app-updates.md`.

#![no_std]

#[cfg(test)]
mod tests;

/// Wire/boot definitions re-exported from `bare-commons::boot` (single
/// source of truth, formerly duplicated/canonical in `bareboot-protocol`
/// and this crate).
pub use bare_commons::boot::{
    BareBootHelper, BootGuard, BootTarget, BootloaderHandoff, NotPresent, SoftResetMailbox,
    BAREBOOT_MAGIC, BLE_OTA_CONTROL_WRITE, BUS_TYPE_CAN, BUS_TYPE_I2C, BUS_TYPE_I3C,
    BUS_TYPE_UART, BUS_TYPE_UART_MULTIBUS, BUS_TYPE_USB, CAN_ADMIN_REBOOT_ID, CAN_CMD_REBOOT,
    I2C_CMD_ENTER_BOOTLOADER, I3C_CCC_RSTACT_BCAST, I3C_CCC_RSTACT_DIRECT,
    I3C_RSTACT_TARGET_RESET, REQUEST_APP, REQUEST_BOOTLOADER, REQUEST_CANBOOT, REQUEST_START_APP,
    SERIAL_BL_REQ, SPI_SYNC, USB_CMD_ENTER_BOOTLOADER, USB_VENDOR_BREQUEST, clear_cookie,
    trigger_ble_ctrl, trigger_can, trigger_i2c, trigger_i3c_byte, trigger_i3c_ccc, trigger_spi,
    trigger_uart, trigger_usb_1200_baud, trigger_usb_dfu_detach, trigger_usb_vendor, write_cookie,
};

#[cfg(test)]
use bare_commons::boot::is_present_words;
