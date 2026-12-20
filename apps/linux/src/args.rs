use std::path::PathBuf;

const FIXTURE: &str = "--fixture";

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Args {
    pub(crate) fixture: Option<PathBuf>,
    pub(crate) rest: Vec<String>,
}

pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Args {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == FIXTURE {
            parsed.fixture = args.next().map(PathBuf::from);
        } else if let Some(path) = arg.strip_prefix("--fixture=") {
            parsed.fixture = Some(PathBuf::from(path));
        } else {
            parsed.rest.push(arg);
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn a_fixture_path_is_taken_out_and_the_rest_goes_to_gtk() {
        let parsed = parse(strings(&[
            "openremote",
            "--fixture",
            "home.json",
            "--gapplication-service",
        ]));
        assert_eq!(parsed.fixture, Some(PathBuf::from("home.json")));
        assert_eq!(parsed.rest, strings(&["openremote", "--gapplication-service"]));
    }

    #[test]
    fn the_fixture_may_be_given_with_an_equals_sign() {
        let parsed = parse(strings(&["openremote", "--fixture=design/states/home-many.json"]));
        assert_eq!(
            parsed.fixture,
            Some(PathBuf::from("design/states/home-many.json"))
        );
        assert_eq!(parsed.rest, strings(&["openremote"]));
    }

    #[test]
    fn without_a_fixture_the_app_runs_live() {
        assert_eq!(parse(strings(&["openremote"])).fixture, None);
        assert_eq!(parse(strings(&["openremote", "--fixture"])).fixture, None);
    }
}
