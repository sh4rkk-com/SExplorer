use super::{is_storage, parse_mounts};
use std::path::Path;

const MOUNTS: &str = "/dev/nvme0n1p2 / ext4 rw,relatime 0 0
proc /proc proc rw 0 0
/dev/loop3 /snap/core/1 squashfs ro 0 0
/dev/sda1 /media/me/My\\040Drive fuseblk rw,uhelper=udisks2 0 0
server:/share /mnt/share nfs4 rw 0 0
tmpfs /run tmpfs rw 0 0
";

#[test]
fn only_real_drives_count_as_storage() {
    let mounts = parse_mounts(MOUNTS);
    let storage: Vec<_> = mounts.iter().filter(|m| is_storage(m)).collect();
    let paths: Vec<_> = storage.iter().map(|m| m.path.as_path()).collect();
    assert_eq!(
        paths,
        [
            Path::new("/"),
            Path::new("/media/me/My Drive"),
            Path::new("/mnt/share")
        ]
    );
}
