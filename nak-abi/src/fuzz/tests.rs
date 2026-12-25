use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::{env, fs};

use super::*;

const CORPUS_VARIABLE: &str = "NAK_FUZZ_CORPUS";

type FuzzTarget<'a> = (&'a str, &'a dyn Fn(&[u8]));

#[test]
#[ignore = "replays the corpus that NAK_FUZZ_CORPUS names"]
fn every_corpus_input_passes_the_fuzz_targets_of_nak_abi() {
    replay_corpus(&[
        ("wire_headers", &check_wire_headers),
        ("wire_meta_query", &check_meta_and_query),
        ("catalog", &check_catalog),
        ("nak_envelope", &check_envelope),
    ]);
}

/// A missing or empty folder fails, so a renamed target is not skipped.
fn replay_corpus(targets: &[FuzzTarget]) {
    let corpus = env::var_os(CORPUS_VARIABLE).expect("NAK_FUZZ_CORPUS names the corpus folder");
    for &(target, check) in targets {
        let folder = Path::new(&corpus).join(target);
        let entries =
            fs::read_dir(&folder).unwrap_or_else(|error| panic!("{} cannot be read: {error}", folder.display()));
        let mut count = 0;
        for entry in entries {
            let path = entry.unwrap().path();
            let data = fs::read(&path).unwrap();
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| check(&data)));
            assert!(outcome.is_ok(), "{target} fails on {}", path.display());
            count += 1;
        }
        assert!(count > 0, "{} is empty", folder.display());
    }
}
