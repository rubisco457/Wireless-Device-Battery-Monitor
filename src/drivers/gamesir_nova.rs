//! GameSir pads over Bluetooth LE (Nova 2 Lite / 启明星 2 and similar).
//!
//! When such a pad is paired over Bluetooth, Windows exposes it as an Xbox-compatible HID device
//! (045E:02E0) and Windows.Gaming.Input answers its battery query with a made-up report — the pad
//! showed 10% on a full charge. The same pad also advertises a Bluetooth LE identity with the
//! standard Battery Service, so the level is read there instead: find the broadcast, connect to
//! its live address, and read 0x2A19.
//!
//! The reading is kept for a couple of minutes between polls: each read opens and closes a
//! Bluetooth LE link beside the classic HID one, which the pad tolerates but does not need to be
//! asked for constantly.
use std::time::{Duration, Instant};

use windows::Devices::Bluetooth::GenericAttributeProfile::{GattCommunicationStatus, GattValueChangedEventArgs};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothLEDevice};

use super::bt_link::{Reading, cached};
use crate::ble;
use crate::device::{DeviceKind, DeviceStatus, PollContext};

/// The identity Windows gives the pad's classic HID link.
const XBOX_COMPAT: (u16, u16) = (0x045E, 0x02E0);
const BATTERY_SERVICE: u128 = 0x0000180F_0000_1000_8000_00805F9B34FB;
const HID_SERVICE: u128 = 0x00001812_0000_1000_8000_00805F9B34FB;
const BATTERY_LEVEL: u128 = 0x00002A19_0000_1000_8000_00805F9B34FB;

fn guid_u128(g: &windows::core::GUID) -> u128 {
    let mut v = g.data1 as u128;
    v = (v << 16) | g.data2 as u128;
    v = (v << 16) | g.data3 as u128;
    for b in g.data4 {
        v = (v << 8) | b as u128;
    }
    v
}

fn value_byte(v: &windows::Storage::Streams::IBuffer) -> Option<i32> {
    use windows::Storage::Streams::DataReader;
    let len = v.Length().ok()? as usize;
    if len == 0 {
        return None;
    }
    let reader = DataReader::FromBuffer(v).ok()?;
    let mut out = vec![0u8; len];
    reader.ReadBytes(&mut out).ok()?;
    out.first().map(|&b| i32::from(b)).filter(|&b| (0..=100).contains(&b))
}

/// Reads 0x2A19 from the pad at `addr`: cached service list first (Windows keeps it for paired
/// devices), a fresh one when that is empty.
fn read_level(addr: u64) -> Option<i32> {
    let device = ble::wait(BluetoothLEDevice::FromBluetoothAddressAsync(addr).ok()?, 5000)?;
    let services = ble::wait(device.GetGattServicesAsync().ok()?, 8000).or_else(|| {
        ble::wait(device.GetGattServicesWithCacheModeAsync(BluetoothCacheMode::Uncached).ok()?, 8000)
    })?;
    if services.Status().ok()? != GattCommunicationStatus::Success {
        return None;
    }
    let list = services.Services().ok()?;
    for i in 0..list.Size().ok()? {
        let Ok(svc) = list.GetAt(i) else { continue };
        if svc.Uuid().map(|u| guid_u128(&u)) != Ok(BATTERY_SERVICE) {
            continue;
        }
        let Some(chars) = svc.GetCharacteristicsAsync().ok().and_then(|op| ble::wait(op, 5000)) else { continue };
        let Ok(cl) = chars.Characteristics() else { continue };
        for j in 0..cl.Size().unwrap_or(0) {
            let Ok(c) = cl.GetAt(j) else { continue };
            if c.Uuid().map(|u| guid_u128(&u)) != Ok(BATTERY_LEVEL) {
                continue;
            }
            if let Some(r) = c.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached).ok().and_then(|op| ble::wait(op, 5000))
                && r.Status().ok() == Some(GattCommunicationStatus::Success)
                && let Some(level) = r.Value().ok().as_ref().and_then(value_byte)
            {
                return Some(level);
            }
            // The value did not come back: subscribe for a moment instead, the pad notifies on
            // change and the first notification arrives without another request.
            let (tx, rx) = std::sync::mpsc::channel();
            let handler = windows::Foundation::TypedEventHandler::new(
                move |_, args: windows::core::Ref<GattValueChangedEventArgs>| {
                    if let Some(a) = args.as_ref()
                        && let Ok(v) = a.CharacteristicValue()
                        && let Some(level) = value_byte(&v)
                    {
                        let _ = tx.send(level);
                    }
                    Ok(())
                },
            );
            let Ok(token) = c.ValueChanged(&handler) else { continue };
            let notify = windows::Devices::Bluetooth::GenericAttributeProfile::GattClientCharacteristicConfigurationDescriptorValue::Notify;
            let _ = c
                .WriteClientCharacteristicConfigurationDescriptorAsync(notify)
                .ok()
                .and_then(|op| ble::wait(op, 4000));
            let got = rx.recv_timeout(Duration::from_millis(3000)).ok();
            let _ = c.RemoveValueChanged(token);
            if got.is_some() {
                return got;
            }
        }
    }
    None
}

/// The address that last answered, so a pad whose broadcast has gone quiet (it stops advertising
/// while the classic HID link is busy) is still reachable.
static LAST: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

fn remember(addr: u64) {
    if let Ok(mut m) = LAST.lock() {
        *m = Some(addr);
    }
}

fn remembered() -> Option<u64> {
    LAST.lock().ok().and_then(|m| *m)
}

/// The pad at `addr`, if it answers: the known address first, then anything on the air.
fn read_at(addr: u64) -> Option<i32> {
    let level = read_level(addr);
    if level.is_some() {
        remember(addr);
    }
    level
}

/// Finds the pad's current Bluetooth LE address. Its broadcast carries the HID service (0x1812)
/// but no name, so the service is the marker; when another HID device is in range its name is
/// checked first.
fn read_pad() -> Option<i32> {
    // A previously working address answers at once when the pad is still there, without waiting
    // for a broadcast that may not come while it is connected over classic Bluetooth.
    if let Some(addr) = remembered()
        && let Some(level) = read_level(addr)
    {
        return Some(level);
    }
    if ble::ensure_watcher() {
        // Give the radio a moment to hear the pad's broadcasts.
        std::thread::sleep(Duration::from_millis(1200));
    }
    let end = Instant::now() + Duration::from_millis(5000);
    let mut candidates: Vec<(u64, String)>;
    loop {
        candidates = ble::find_adverts(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.contains("gamesir")
                || lower.contains("nova")
                || lower.contains("启明星")
                || a.uuids.iter().any(|u| *u == HID_SERVICE)
        })
        .into_iter()
        .map(|(addr, a)| (addr, a.name.to_ascii_lowercase()))
        .collect();
        // A broadcast with a matching name is the pad itself; without one, take what is on the air.
        if !candidates.is_empty() || Instant::now() >= end {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    // Named candidates first, so another HID device nearby cannot win over the pad.
    candidates.sort_by_key(|(_, name)| std::cmp::Reverse(!name.is_empty()));
    for (addr, _) in candidates {
        if let Some(level) = read_at(addr) {
            return Some(level);
        }
    }
    None
}

pub fn poll(ctx: &mut PollContext) {
    // The pad's classic HID link says 045E:02E0; a battery report from Windows.Gaming.Input is
    // synthetic for that identity (a full pad showed 10%), so it is claimed either way.
    let pad_present = ctx.colls.iter().any(|c| (c.vid, c.pid) == XBOX_COMPAT && c.page() == 0x01 && c.usage() == 0x05)
        || ctx.out.iter().any(|s| s.key.starts_with("xbox:02E0"));
    if pad_present {
        ctx.claim(XBOX_COMPAT.0, XBOX_COMPAT.1);
    }

    if !pad_present {
        return;
    }
    // The scan runs with the read, so the throttle covers both: listening for the pad's broadcast
    // costs a couple of seconds and does not need to happen on every poll. The last level is kept
    // for longer than the interval between reads, so a single missed read does not blank the strip.
    let reading = cached("gamesir:nova", 45, 600, true, || read_pad().map(|p| Reading::level(p, false)));
    let Some(r) = reading else {
        ctx.out.push(DeviceStatus {
            key: "gamesir:nova".into(),
            name: "GameSir controller".into(),
            kind: DeviceKind::Gamepad,
            via: "Bluetooth".into(),
            percent: -1,
            ..Default::default()
        });
        return;
    };
    ctx.out.push(DeviceStatus {
        key: "gamesir:nova".into(),
        name: "GameSir controller".into(),
        kind: DeviceKind::Gamepad,
        via: "Bluetooth".into(),
        percent: r.percent,
        charging: r.charging,
        ..Default::default()
    });
}
