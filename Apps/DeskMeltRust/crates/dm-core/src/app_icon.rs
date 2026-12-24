//! Picking the frame of an icon file (`.ico`) that fits the size the shell, or a window, asks for: a frame shrunk by
//! the system looks worse than one drawn for that size. Shared by the Windows server (notification area) and client
//! (About page).

/// The data of the frame to use for an icon of `size` pixels: the smallest frame that is at least that large, else the
/// largest one. The bytes are what `CreateIconFromResourceEx` takes (a PNG, or a DIB with its mask). `None` if `ico`
/// is not an icon file.
pub fn frame_for(ico: &[u8], size: u32) -> Option<&[u8]> {
    let count = usize::from(u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?));
    if ico.get(2..4)? != [1, 0] {
        return None;
    }
    let mut frames = Vec::with_capacity(count);
    for index in 0..count {
        let entry = ico.get(6 + index * 16..6 + (index + 1) * 16)?;
        let width = if entry[0] == 0 { 256 } else { u32::from(entry[0]) };
        let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        frames.push((width, ico.get(offset..offset.checked_add(length)?)?));
    }
    frames
        .iter()
        .filter(|(width, _)| *width >= size)
        .min_by_key(|(width, _)| *width)
        .or_else(|| frames.iter().max_by_key(|(width, _)| *width))
        .map(|(_, data)| *data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(widths: &[u8]) -> Vec<u8> {
        let mut file = vec![0, 0, 1, 0, widths.len() as u8, 0];
        let first_frame = 6 + 16 * widths.len() as u32;
        for (index, width) in widths.iter().enumerate() {
            file.extend([*width, *width, 0, 0, 1, 0, 32, 0]);
            file.extend(1u32.to_le_bytes());
            file.extend((first_frame + index as u32).to_le_bytes());
        }
        file.extend(widths); // each frame is one byte: its own width
        file
    }

    #[test]
    fn picks_the_smallest_frame_that_is_large_enough() {
        let file = sample(&[16, 24, 32, 48]);
        assert_eq!(frame_for(&file, 16), Some(&[16][..]));
        assert_eq!(frame_for(&file, 20), Some(&[24][..]));
        assert_eq!(frame_for(&file, 32), Some(&[32][..]));
        assert_eq!(frame_for(&file, 33), Some(&[48][..]));
    }

    #[test]
    fn falls_back_to_the_largest_frame() {
        let file = sample(&[16, 32]);
        assert_eq!(frame_for(&file, 64), Some(&[32][..]));
    }

    #[test]
    fn a_width_of_zero_means_256() {
        let file = sample(&[32, 0]);
        assert_eq!(frame_for(&file, 100), Some(&[0][..]));
    }

    #[test]
    fn rejects_files_that_are_not_icons() {
        assert_eq!(frame_for(&[], 16), None);
        assert_eq!(frame_for(&[0, 0, 2, 0, 1, 0], 16), None);
        assert_eq!(frame_for(&sample(&[16])[..20], 16), None);
    }
}
