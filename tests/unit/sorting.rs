use super::*;

fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    names.sort_by_key(|n| name_sort_key(n));
    names
}

#[test]
fn numbers_in_names_sort_by_value() {
    assert_eq!(
        sorted(&["file10.txt", "file2.txt", "File1.txt"]),
        ["File1.txt", "file2.txt", "file10.txt"]
    );
}

#[test]
fn case_does_not_matter_and_accents_stay_with_their_letter() {
    assert_eq!(name_sort_key("Notes"), name_sort_key("nOTES"));
    assert_eq!(sorted(&["zeta", "élan", "echo"]), ["echo", "élan", "zeta"]);
}

#[cfg(windows)]
#[test]
fn the_order_is_the_one_windows_uses() {
    use windows::Win32::UI::Shell::StrCmpLogicalW;
    use windows::core::HSTRING;
    let names = [
        "a1",
        "a01",
        "a 1",
        "a-1",
        "a_1",
        "a10",
        "a2",
        "img (2)",
        "img (10)",
        "img",
        "Ωμέγα",
        "άλφα",
        "[x]",
        "#tag",
        "~tmp",
        "v1.10",
        "v1.9",
        "2024-01",
        "2024-1-2",
        "100%",
    ];
    for a in names {
        for b in names {
            let windows = unsafe { StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) };
            let ours = name_sort_key(a).cmp(&name_sort_key(b)) as i32;
            if ours != 0 {
                assert_eq!(windows.signum(), ours, "{a:?} against {b:?}");
            }
        }
    }
}
