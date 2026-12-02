//! MCHOSE R9 headset on its 2.4 GHz dongle (3837:6013, manufacturer string "bestechnic").
//!
//! The R9 does not answer the X9's `55 65 01` read, and its vendor collection is not FF90 but
//! FF07:0222 (only four collections in total). Its real exchange was captured from M HUB on this
//! hardware and then confirmed against M HUB's own stored state (`batteryLevel` 54,
//! `chargeStatus` "discharge" while the display rounds to 50 % with `batteryPrecision` 10):
//!
//!   request  55 AA 01 00 01 00 01 0B 00 ...
//!   reply    55 AA 01 01 03 00 01 0B 01 35 3C 00 ...
//!                                   ^^ ^^ ^^
//!                                   |  |  +- unlabelled third byte (60 here)
//!                                   |  +---- level in percent (0x35 = 53 %)
//!                                   +------- link state: 01 while discharging
//!
//! Level 0x35 matched the value M HUB itself read at the same moment (53 vs its stored 54).
//! The reply carries no charging/full flag that could be verified on hardware, so only the level
//! is reported. Any other command byte is left alone: the headset ignores commands it does not
//! implement, but several of its commands do change settings.
use crate::device::{DeviceKind, DeviceStatus, PollContext};
use crate::hid::HidDev;

const VID: u16 = 0x3837;
const PID: u16 = 0x6013;
const REQUEST: [u8; 8] = [0x55, 0xAA, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0B];
const REPLY_MS: u64 = 1200;

/// Level in percent from the call/reply frame above (report id included).
pub fn parse(r: &[u8]) -> Option<i32> {
    let ok = r.len() >= 11
        && r[0] == 0x55
        && r[1] == 0xAA
        && r[2] == 0x01
        && r[3] == 0x01
        && r[7] == 0x0B
        && r[8] == 0x01
        && r[9] <= 100;
    ok.then(|| i32::from(r[9]))
}

pub fn poll(ctx: &mut PollContext) {
    if ctx.is_claimed(VID, PID) {
        return;
    }
    let colls = ctx.find(VID, PID, |c| {
        c.page() == 0xFF07 && c.usage() == 0x0222 && c.in_len() == 64 && c.out_len() == 64
    });
    if colls.is_empty() {
        return;
    }
    let base = DeviceStatus {
        key: "mchose:r9".into(),
        name: "MCHOSE R9".into(),
        kind: DeviceKind::Headset,
        via: "2.4 GHz dongle".into(),
        hw: Some((VID, PID)),
        grace_sec: 600,
        ..Default::default()
    };
    let s = match colls
        .iter()
        .find_map(|c| HidDev::open(c)?.ask(&REQUEST, REPLY_MS, parse))
    {
        Some(percent) => DeviceStatus {
            percent,
            full: percent >= 100,
            ..base
        },
        None => DeviceStatus {
            connected: false,
            ..base
        },
    };
    ctx.add(s, VID, PID);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies() {
        // Real reply captured from the dongle: 53 %.
        assert_eq!(
            parse(&[
                0x55, 0xAA, 0x01, 0x01, 0x03, 0x00, 0x01, 0x0B, 0x01, 0x35, 0x3C, 0x00
            ]),
            Some(53)
        );
        // The request itself read back is not a level.
        assert_eq!(parse(&[0x55, 0xAA, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0B]), None);
        // An X9-style reply is a different device.
        assert_eq!(parse(&[0x55, 0x65, 76, 0x02, 0x00]), None);
        // Out of range.
        assert_eq!(
            parse(&[
                0x55, 0xAA, 0x01, 0x01, 0x03, 0x00, 0x01, 0x0B, 0x01, 0xFF, 0x3C, 0x00
            ]),
            None
        );
    }
}
