//! One share of the `ordo` crate's unit tests.
//!
//! They are the longest part of verification, so CI runs them as several shares
//! side by side. Every test is in exactly one share: the list comes from the
//! test binary itself, so a new test needs no entry anywhere.

use std::{path::Path, process::Command, str::FromStr};

use crate::{XtaskResult, run};

/// The most characters of test names given to one command. Windows takes
/// 32,767 for a whole command line.
const NAMES_PER_COMMAND: usize = 28_000;

const ORDO_TESTS: [&str; 6] = ["test", "-p", "ordo", "--lib", "--locked", "--"];

/// Share `number` of `of`, counted from 1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Share {
    number: usize,
    of: usize,
}

impl FromStr for Share {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let refused = || format!("`{text}` is not a share such as 1/4");
        let (number, of) = text.split_once('/').ok_or_else(refused)?;
        let number = number.parse().map_err(|_| refused())?;
        let of = of.parse().map_err(|_| refused())?;
        if number == 0 || number > of {
            return Err(refused());
        }
        Ok(Self { number, of })
    }
}

impl Share {
    /// Every `of`th test, so that the slow ones of one module are spread out.
    fn of_tests<'a>(self, tests: &[&'a str]) -> Vec<&'a str> {
        let first = self.number - 1;
        tests.iter().skip(first).step_by(self.of).copied().collect()
    }
}

/// The tests in what `--list --format terse` prints.
fn listed(output: &str) -> Vec<&str> {
    let lines = output.lines();
    lines
        .filter_map(|line| line.strip_suffix(": test"))
        .collect()
}

/// `tests` in groups short enough for one command each.
fn commands<'a>(tests: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut groups: Vec<Vec<&str>> = Vec::new();
    let mut length = 0;
    for &test in tests {
        // A space goes before each name.
        let added = test.len() + 1;
        match groups.last_mut() {
            Some(group) if length + added <= NAMES_PER_COMMAND => {
                length += added;
                group.push(test);
            }
            _ => {
                length = added;
                groups.push(vec![test]);
            }
        }
    }
    groups
}

/// Runs `share` of the `ordo` crate's unit tests.
pub(crate) fn run_ordo_tests(root: &Path, share: Share) -> XtaskResult<()> {
    let list = Command::new("cargo")
        .args(ORDO_TESTS)
        .args(["--list", "--format", "terse"])
        .current_dir(root)
        .stderr(std::process::Stdio::inherit())
        .output()?;
    if !list.status.success() {
        return Err("the tests of `ordo` could not be listed".into());
    }
    let output = String::from_utf8(list.stdout)?;
    let tests = listed(&output);
    let mine = share.of_tests(&tests);
    if mine.is_empty() {
        return Err("this share has no tests".into());
    }
    println!(
        "share {} of {}: {} of {} tests",
        share.number,
        share.of,
        mine.len(),
        tests.len()
    );
    for names in commands(&mine) {
        let mut args = ORDO_TESTS.to_vec();
        args.push("--exact");
        args.extend(names);
        run(root, "cargo", &args).map_err(|_| "tests of `ordo` failed")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_test_is_in_exactly_one_share() {
        let names: Vec<String> = (0..11).map(|at| format!("a::test_{at}")).collect();
        let tests: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut run: Vec<&str> = (1..=4)
            .flat_map(|number| Share { number, of: 4 }.of_tests(&tests))
            .collect();
        run.sort_by_key(|name| tests.iter().position(|test| test == name));
        assert_eq!(run, tests);
    }

    #[test]
    fn long_lists_are_run_as_several_short_commands() {
        let name = "a".repeat(NAMES_PER_COMMAND / 3);
        let tests = vec![name.as_str(); 5];
        let groups = commands(&tests);
        assert_eq!(groups.concat(), tests);
        assert!(groups.len() > 1);
        for group in groups {
            let length: usize = group.iter().map(|test| test.len() + 1).sum();
            assert!(length <= NAMES_PER_COMMAND);
        }
    }

    #[test]
    fn only_tests_are_taken_from_the_list() {
        let output = "a::first: test\nb::speed: benchmark\nb::second: test\n";
        assert_eq!(listed(output), ["a::first", "b::second"]);
    }

    #[test]
    fn a_share_out_of_range_is_refused() {
        assert_eq!("2/4".parse(), Ok(Share { number: 2, of: 4 }));
        for wrong in ["0/4", "5/4", "4", "a/b", ""] {
            assert!(wrong.parse::<Share>().is_err(), "{wrong}");
        }
    }
}
