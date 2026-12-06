# bareboot-helper

Transport-agnostic application-side BareBoot client library (`no_std`, zero
allocation, depends only on `bareboot-protocol`).

Running firmware uses this crate to:

- **Recognize** host "enter bootloader" triggers on any transport — I2C
  single-byte `0xF0` strobe, I3C CCC `RSTACT`, CAN admin reboot with UID
  match, UART in-band magic, SPI sync prefix, USB vendor request /
  1200-baud touch / DFU detach, BLE OTA control — via pure decoder
  functions (`trigger_i2c`, `trigger_i3c_ccc`, …).
- **Record** the active bus identity generically
  (`set_active_bus(bus_type, node_id)`, protocol `BUS_TYPE_*` encoding).
- **Enter** BareBoot through the platform handoff
  (`BareBootHelper::enter` / `enter_checked`) — disarm, mailbox + cookie,
  reset — plus a healthy-start signal that clears the boot-loop guard.

The crate is deliberately transport-agnostic: it contains no bus drivers,
no per-transport configuration, and no reset implementation. The platform
HAL implements [`BootloaderHandoff`] (disarm + reset) and [`BootGuard`]
(guard clear); reference implementations live in the `barefoc-hal` crates
(`barefoc-stm32`, `barefoc-esp32`, `barefoc-rp`, …).

Crash recovery contract: the application's panic/HardFault handlers call
the HAL's failsafe recovery (same mailbox+reset sequence); a hang is
bounded by the independent watchdog into the bootloader's boot-loop
guard, which parks repeated crashes in bootloader listening instead of
looping — so a faulting app can never lock the device out of I2C updates.

## Usage

```toml
# Cargo.toml
bareboot-helper = { path = "../bareboot-helper" }   # or a pinned git rev / version
bareboot-protocol = { path = "../bareBoot/crates/bareboot-protocol" }  # transitive, normally unneeded directly
```

```rust
use bareboot_helper::{BareBootHelper, BootTarget, BUS_TYPE_I2C};

// Once the bus address is resolved:
let mut boot = BareBootHelper::new(BootTarget::new(0x0800_0000, 0x0800_4000, 0x2000_8000));
boot.set_active_bus(BUS_TYPE_I2C, node_id);

// In the bus ISR/task, feeding frames from your transport:
if boot.triggered_i2c(frame) {
    boot.enter(&mut my_handoff); // disarm + mailbox + reset, never returns
}

// After healthy init:
boot.healthy_start_completed(&mut my_watchdog);
```

Wire constants and the `SoftResetMailbox` type are re-exported from
`bareboot-protocol` — the single source of truth for the mailbox format.
