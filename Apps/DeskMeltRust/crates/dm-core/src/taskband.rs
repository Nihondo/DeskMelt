//! The taskbar's pins as Windows keeps them in `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband`,
//! value `Favorites`: for each pin, in taskbar order, a zero byte, a little-endian u32 size and an absolute shell item
//! ID list (PIDL) of that size; 0xFF ends the list. Pinned packaged apps (Microsoft Store, Settings, those Windows
//! pins itself) are only here: the `User Pinned\TaskBar` folder holds the shortcuts of the others.

/// The pins' item ID lists, each with its two-byte terminator; whatever follows a malformed entry is left out.
pub fn favorite_items(blob: &[u8]) -> Vec<&[u8]> {
    let mut items = Vec::new();
    let mut rest = blob;
    while let [0, a, b, c, d, tail @ ..] = rest {
        let size = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        if size < 2 || size > tail.len() || tail[size - 2..size] != [0, 0] {
            break;
        }
        items.push(&tail[..size]);
        rest = &tail[size..];
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pidl: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0];
        bytes.extend_from_slice(&(pidl.len() as u32).to_le_bytes());
        bytes.extend_from_slice(pidl);
        bytes
    }

    #[test]
    fn reads_the_pins_in_order() {
        let first = [4, 0, 0x1f, 0x80, 0, 0];
        let second = [3, 0, 0x31, 3, 0, 0x32, 0, 0];
        let mut blob = entry(&first);
        blob.extend(entry(&second));
        blob.push(0xff);
        assert_eq!(favorite_items(&blob), vec![&first[..], &second[..]]);
    }

    #[test]
    fn stops_at_a_malformed_entry() {
        let pin = [4, 0, 0x1f, 0x80, 0, 0];
        let mut blob = entry(&pin);
        // Longer than what is left.
        blob.extend_from_slice(&[0, 0x40, 0, 0, 0, 1, 2]);
        assert_eq!(favorite_items(&blob), vec![&pin[..]]);
        // No terminator.
        assert!(favorite_items(&entry(&[4, 0, 0x1f, 0x80])).is_empty());
        assert!(favorite_items(&[]).is_empty());
    }
}
