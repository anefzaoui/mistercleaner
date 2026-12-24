//! Random damage: whatever a disk says, a search ends, without a panic, and what it lists lies on
//! the disk. (Debug builds stop on any arithmetic that overflows, so that counts as a panic too.)

use std::io::Cursor;

use mcl_recover::made_up::{Made, ROOT, files};
use mcl_recover::{Disk, Found, Place, Scan, deep, quick};

/// Numbers without a pattern, the same for the same seed.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn made() -> Made {
    let mut m = Made::default();
    let photos = m.folder(ROOT, "Photos of the harbour", false);
    let old = m.folder(photos, "Old", true);
    let top = m.folder(ROOT, "$Recycle.Bin", false);
    let bin = m.folder(top, "S-1-5-21-1-2-3-1001", false);
    m.binned(bin, r"E:\Photos\Emptied boat.png", files::png(30, 30), true);
    m.binned(bin, r"E:\Photos\Kept boat.png", files::png(30, 30), false);
    for (n, (name, content)) in files::all().into_iter().enumerate() {
        let folder = [ROOT, photos, old][n % 3];
        m.file(folder, name, content, n % 5 != 0);
    }
    let spread = m.file(
        photos,
        "Spread out over the drive.jpg",
        files::jpeg(20_000),
        true,
    );
    m.items[spread].spread = true;
    m.items[spread].clusters = vec![300, 302, 304, 306, 308];
    let note = m.file(old, "Note.txt", b"Water the plants.".to_vec(), true);
    m.items[note].inside = true;
    m
}

/// Changes a few places, most of them where the disk isn't empty.
fn damage(disk: &mut [u8], full: &[usize], dice: &mut Dice) {
    for _ in 0..1 + dice.below(24) {
        let at = full[dice.below(full.len())] * 512 + dice.below(512);
        let n = [1, 2, 4, 8][dice.below(4)].min(disk.len() - at);
        match dice.below(6) {
            0 => disk[at..at + n].fill(0xFF),
            1 => disk[at..at + n].fill(0),
            2 => disk[at] ^= 1 << dice.below(8),
            3 => {
                let from = full[dice.below(full.len())] * 512;
                disk.copy_within(from..from + 512, at / 512 * 512);
            }
            // A small number, where a large one was.
            4 => disk[at] = dice.below(40) as u8,
            _ => disk[at..at + n].fill_with(|| dice.next() as u8),
        }
    }
}

fn check(f: &Found, disk: &mut Disk<Cursor<Vec<u8>>>, what: &str) {
    if let Place::Pieces { pieces, .. } = &f.place {
        for p in pieces {
            let end = p.at.unwrap_or(0) + p.len;
            assert!(p.at.is_none() || end <= disk.len(), "{what}: {f:?}");
        }
    }
    // Its start, its end and past it: whatever comes, it comes back.
    let mut b = [0; 100];
    for at in [0, f.size / 2, f.size.saturating_sub(50), f.size, u64::MAX] {
        if let Ok(n) = f.read(disk, at, &mut b) {
            assert_eq!(n as u64, f.size.saturating_sub(at).min(100), "{what}");
        }
    }
    assert!(!f.why.text().is_empty());
}

fn rounds(name: &str, disk: &[u8], seeds: std::ops::Range<u64>) {
    // The sectors that hold something: the file system's, and the files'.
    let full: Vec<usize> = (disk.chunks(512).enumerate())
        .filter(|(_, s)| s.iter().any(|b| *b != 0))
        .map(|(n, _)| n)
        .collect();
    let (mut found, mut refused) = (0, 0);
    for seed in seeds {
        let mut dice = Dice(seed);
        let mut bytes = disk.to_vec();
        damage(&mut bytes, &full, &mut dice);
        if dice.below(8) == 0 {
            bytes.truncate(dice.below(disk.len()));
        }
        let what = format!("{name}, seed {seed}");
        let mut disk = Disk::new(Cursor::new(bytes)).unwrap();
        // More steps than a sound disk of this size needs by far: a search that goes on for ever
        // is stopped here, and fails.
        let mut steps = 0u64;
        let mut go = |_, _, _| {
            steps += 1;
            steps < 1_000_000
        };
        let mut scan = quick(&mut disk, &mut go).unwrap_or_else(|_| {
            refused += 1;
            Scan::default()
        });
        deep(&mut disk, &mut scan, &mut go);
        assert!(!scan.stopped, "{what}");
        found += scan.files.len();
        for f in &scan.files {
            check(f, &mut disk, &what);
        }
    }
    // The damage leaves most disks readable: else this would test nothing.
    assert!(
        found > 1000 && refused < 150,
        "{name}: {found} files, {refused} refused"
    );
}

#[test]
fn ntfs_with_random_damage() {
    rounds("NTFS", &made().ntfs(), 0..300);
}

#[test]
fn fat32_with_random_damage() {
    rounds("FAT32", &made().fat32(), 1000..1300);
}

#[test]
fn exfat_with_random_damage() {
    rounds("exFAT", &made().exfat(), 2000..2300);
}

/// Nothing but noise, behind a sound first sector.
#[test]
fn noise_behind_a_sound_start() {
    let made = made();
    for (name, mut disk, start) in [
        ("NTFS", made.ntfs(), 512),
        ("FAT32", made.fat32(), 512),
        ("exFAT", made.exfat(), 512),
    ] {
        for seed in 0..5 {
            let mut dice = Dice(seed);
            disk[start..].fill_with(|| dice.next() as u8);
            let mut d = Disk::new(Cursor::new(disk.clone())).unwrap();
            let scan = quick(&mut d, &mut |_, _, _| true);
            let mut scan = scan.unwrap_or_default();
            deep(&mut d, &mut scan, &mut |_, _, _| true);
            for f in &scan.files {
                check(f, &mut d, name);
            }
        }
    }
}
