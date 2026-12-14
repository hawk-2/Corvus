use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use corvus::hunter_login::{self, DEFAULT_EMAIL_DOMAIN, DEFAULT_INSTANCE, School};

const HELP: &str = "\
Generate a Corvus session file for a Blackbaud school.

Usage: corvus-login [OPTIONS] [USERNAME]

USERNAME is your school username, or a full school email (student@school.org).
When it is omitted, CORVUS_USERNAME or BB_USERNAME is used, otherwise you are
prompted.

Options:
  --instance <SUBDOMAIN>   Blackbaud instance, the part before .myschoolapp.com
                           (default: hunterschools, or CORVUS_INSTANCE)
  --email-domain <DOMAIN>  School email domain used for the sign-in hint
                           (default: the domain in USERNAME, else
                           hunterschools.org; CORVUS_EMAIL_DOMAIN also works)
  --session-file <PATH>    Write somewhere other than ~/.corvus/session.json
  --timeout <SECONDS>      How long to wait for the browser callback (default: 300)
  --no-open                Print the sign-in URL without opening a browser
  -h, --help               Show this help
  -V, --version            Show the version

Signing in needs capture.user.js, the same userscript Bromine uses:
https://raw.githubusercontent.com/TogiFerretFerret/blackbaud-tui/main/capture.user.js

The file is written with mode 0600 and Corvus loads it automatically when
CORVUS_HUNTER_SESSION is not set. The saved file records the school instance,
so Corvus contacts the same Blackbaud instance you signed in to.";

#[tokio::main]
async fn main() -> Result<()> {
    let args = match Args::parse(std::env::args().skip(1))? {
        Some(args) => args,
        None => return Ok(()),
    };
    let (username, username_domain) = args.username()?;
    let school = args.school(username_domain.as_deref())?;
    let path = args.path()?;

    println!(
        "Blackbaud sign-in for {username}@{} ({})",
        school.email_domain, school.instance
    );
    let session = hunter_login::interactive_login(&username, &school, &path, args.timeout, |url| {
        println!("\nOpen this URL and complete sign-in:\n\n  {url}\n");
        if args.open {
            if hunter_login::open_in_browser(url) {
                println!("Opened your browser. Waiting for the userscript callback...");
            } else {
                println!("Could not open a browser. Open the URL above manually.");
            }
        } else {
            println!("Waiting for the userscript callback...");
        }
    })
    .await?;

    println!(
        "\nSaved session for {} to {}",
        session.username,
        path.display()
    );
    println!("\nStart Corvus with:");
    println!("  export CORVUS_GRPC_TOKEN=\"$(openssl rand -hex 32)\"");
    println!("  CORVUS_PROFILE=hunter cargo run --locked --bin corvus");
    Ok(())
}

struct Args {
    username: Option<String>,
    instance: Option<String>,
    email_domain: Option<String>,
    session_file: Option<PathBuf>,
    timeout: Duration,
    open: bool,
}

impl Args {
    fn parse(arguments: impl Iterator<Item = String>) -> Result<Option<Self>> {
        let mut args = Self {
            username: None,
            instance: None,
            email_domain: None,
            session_file: None,
            timeout: Duration::from_secs(300),
            open: true,
        };
        let mut arguments = arguments.peekable();
        let mut positional_only = false;

        while let Some(argument) = arguments.next() {
            if !positional_only && argument == "--" {
                positional_only = true;
            } else if !positional_only && matches!(argument.as_str(), "-h" | "--help") {
                println!("{HELP}");
                return Ok(None);
            } else if !positional_only && matches!(argument.as_str(), "-V" | "--version") {
                println!("corvus-login {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            } else if !positional_only && argument == "--no-open" {
                args.open = false;
            } else if !positional_only && argument == "--session-file" {
                let value = arguments.next().context("--session-file requires a path")?;
                args.session_file = Some(PathBuf::from(value));
            } else if !positional_only && argument == "--instance" {
                args.instance = Some(
                    arguments
                        .next()
                        .context("--instance requires a subdomain")?,
                );
            } else if !positional_only && argument == "--email-domain" {
                args.email_domain = Some(
                    arguments
                        .next()
                        .context("--email-domain requires a domain")?,
                );
            } else if !positional_only && argument == "--timeout" {
                let value = arguments
                    .next()
                    .context("--timeout requires a number of seconds")?;
                args.timeout = parse_timeout(&value)?;
            } else if let Some(value) = argument.strip_prefix("--session-file=") {
                args.session_file = Some(PathBuf::from(value));
            } else if let Some(value) = argument.strip_prefix("--instance=") {
                args.instance = Some(value.to_owned());
            } else if let Some(value) = argument.strip_prefix("--email-domain=") {
                args.email_domain = Some(value.to_owned());
            } else if let Some(value) = argument.strip_prefix("--timeout=") {
                args.timeout = parse_timeout(value)?;
            } else if !positional_only && argument.starts_with('-') {
                bail!("unknown option {argument:?}\n\n{HELP}");
            } else if args.username.replace(argument).is_some() {
                bail!("expected one username\n\n{HELP}");
            }
        }

        Ok(Some(args))
    }

    fn username(&self) -> Result<(String, Option<String>)> {
        if let Some(username) = &self.username {
            return hunter_login::split_username(username);
        }
        if let Some(username) = env_value("CORVUS_USERNAME") {
            return hunter_login::split_username(&username);
        }
        if let Some(username) = env_value("BB_USERNAME") {
            return hunter_login::split_username(&username);
        }
        if !io::stdin().is_terminal() {
            bail!("provide your school username or email, or set CORVUS_USERNAME");
        }
        eprint!("School username or email: ");
        io::stderr().flush()?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        if line.trim().is_empty() {
            bail!("enter your school username or email");
        }
        hunter_login::split_username(&line)
    }

    fn school(&self, username_domain: Option<&str>) -> Result<School> {
        let instance = self
            .instance
            .clone()
            .or_else(|| env_value("CORVUS_INSTANCE"))
            .unwrap_or_else(|| DEFAULT_INSTANCE.to_owned());
        let email_domain = self
            .email_domain
            .clone()
            .or_else(|| env_value("CORVUS_EMAIL_DOMAIN"))
            .or_else(|| username_domain.map(str::to_owned));
        let email_domain = match email_domain {
            Some(domain) => domain,
            None if instance == DEFAULT_INSTANCE => DEFAULT_EMAIL_DOMAIN.to_owned(),
            None => {
                bail!("provide a full school email or --email-domain for the {instance:?} instance")
            }
        };
        School::new(&instance, &email_domain)
    }

    fn path(&self) -> Result<PathBuf> {
        match &self.session_file {
            Some(path) => Ok(path.clone()),
            None => hunter_login::session_path(),
        }
    }
}

fn env_value(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|value| !value.is_empty())
}

fn parse_timeout(value: &str) -> Result<Duration> {
    let seconds: u64 = value
        .parse()
        .with_context(|| format!("invalid timeout {value:?}"))?;
    if seconds == 0 {
        bail!("the timeout must be at least one second");
    }
    Ok(Duration::from_secs(seconds))
}
