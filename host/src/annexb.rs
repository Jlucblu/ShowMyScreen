//! H.264 as encoders put it out (Annex B: NAL units after start codes) into what the client takes: SPS and PPS
//! on their own, the picture's units with 4-byte lengths (AVCC).

/// The NAL units between start codes (00 00 01, or with one more zero before).
pub fn units(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = None;
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i..i + 3] == [0, 0, 1] {
            if let Some(s) = start {
                push(&mut out, &data[s..i]);
            }
            start = Some(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    if let Some(s) = start {
        push(&mut out, &data[s..]);
    }
    out
}

/// A unit never ends with a zero: those belong to the next start code or are padding.
fn push<'a>(out: &mut Vec<&'a [u8]>, unit: &'a [u8]) {
    let end = unit.iter().rposition(|&b| b != 0).map_or(0, |p| p + 1);
    if end > 0 {
        out.push(&unit[..end]);
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Picture {
    pub sps: Option<Vec<u8>>,
    pub pps: Option<Vec<u8>>,
    /// the units of the picture itself with their lengths; empty if there were none
    pub data: Vec<u8>,
    pub keyframe: bool,
}

pub fn picture(annexb: &[u8]) -> Picture {
    let mut p = Picture::default();
    for u in units(annexb) {
        match u[0] & 0x1f {
            7 => p.sps = Some(u.to_vec()),
            8 => p.pps = Some(u.to_vec()),
            9 | 12 => {} // access unit delimiter, filler: nothing for the decoder
            t => {
                p.keyframe |= t == 5;
                p.data.extend_from_slice(&(u.len() as u32).to_be_bytes());
                p.data.extend_from_slice(u);
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_split_at_both_kinds_of_start_code() {
        assert_eq!(units(&[0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 4]), [&[0x67u8, 1, 2][..], &[0x68, 3], &[0x65, 4]]);
        assert!(units(&[]).is_empty() && units(&[0, 0, 1]).is_empty() && units(&[1, 2, 3, 4]).is_empty());
    }

    #[test]
    fn an_escaped_zero_run_is_not_a_start_code() {
        // 00 00 03 01 inside a unit stays as it is
        assert_eq!(units(&[0, 0, 1, 0x41, 0, 0, 3, 1, 9]), [&[0x41u8, 0, 0, 3, 1, 9][..]]);
    }

    #[test]
    fn a_keyframe_gives_its_parameters_apart() {
        let p = picture(&[0, 0, 0, 1, 9, 0x10, 0, 0, 0, 1, 0x67, 7, 0, 0, 0, 1, 0x68, 8, 0, 0, 1, 0x65, 5, 6, 0, 0, 1, 0x65, 7]);
        assert_eq!(p, Picture { sps: Some(vec![0x67, 7]), pps: Some(vec![0x68, 8]), data: vec![0, 0, 0, 3, 0x65, 5, 6, 0, 0, 0, 2, 0x65, 7], keyframe: true });
    }

    #[test]
    fn a_plain_frame_is_no_keyframe_and_loses_its_filler() {
        let p = picture(&[0, 0, 0, 1, 0x41, 1, 2, 0, 0, 0, 1, 0x0c, 0xff, 0xff, 0x80]);
        assert_eq!(p, Picture { data: vec![0, 0, 0, 3, 0x41, 1, 2], ..Default::default() });
    }
}
