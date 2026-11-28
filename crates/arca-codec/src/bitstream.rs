//! Inspeção de bitstream H.264 Annex B.

/// Tipos de NAL unit presentes num access unit Annex B (H.264).
pub fn h264_nal_types(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < data.len() {
        let sc3 = data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1;
        let sc4 = i + 4 < data.len() && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 0 && data[i + 3] == 1;
        if sc3 || sc4 {
            let start = i + if sc4 { 4 } else { 3 };
            if start < data.len() {
                out.push(data[start] & 0x1f);
            }
            i = start;
        } else {
            i += 1;
        }
    }
    out
}

/// O access unit contém um IDR (NAL tipo 5)?
pub fn h264_is_idr(data: &[u8]) -> bool {
    h264_nal_types(data).contains(&5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_start_codes() {
        let au = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 9, 9];
        assert_eq!(h264_nal_types(&au), vec![7, 8, 5]);
        assert!(h264_is_idr(&au));
    }
}
