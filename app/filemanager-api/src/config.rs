//! The configuration from CLI or `FILEMANAGER_*` environment variables.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use filemanager::{Bucket, DuckDbConfig};

/// Runs the filemanager Query API.
#[derive(Debug, Parser)]
#[command(version, about)]
pub(crate) struct Args {
    /// The buckets to serve, e.g:
    /// `[{"bucket": "...", "account": "...", "archiveTiers": false}]`.
    #[arg(long, env = "FILEMANAGER_BUCKETS", value_parser = buckets)]
    buckets: Buckets,
    /// The region of the buckets. Defaults to `AWS_REGION`, or `ap-southeast-2`.
    #[arg(long, env = "FILEMANAGER_REGION")]
    region: Option<String>,
    /// The most memory DuckDB can use. Defaults to 4GB, or in Lambda, 75% of the function's memory.
    #[arg(long, env = "FILEMANAGER_MEMORY_LIMIT")]
    memory_limit: Option<String>,
    /// The DuckDB's threads. Defaults to the number of CPU cores.
    #[arg(long, env = "FILEMANAGER_THREADS")]
    threads: Option<u32>,
    /// Where DuckDB spills data that doesn't fit in memory. Defaults to a folder in the OS's temp
    /// folder.
    #[arg(long, env = "FILEMANAGER_TEMP_DIRECTORY")]
    temp_directory: Option<PathBuf>,
    /// Where DuckDB's extensions are. Defaults to `~/.duckdb/extensions`.
    #[arg(long, env = "FILEMANAGER_EXTENSION_DIRECTORY")]
    extension_directory: Option<PathBuf>,
    /// Lets DuckDB download missing extensions. Only for running locally.
    #[arg(long, env = "FILEMANAGER_AUTO_INSTALL")]
    auto_install: bool,
    /// The address to listen on, outside Lambda.
    #[arg(long, env = "FILEMANAGER_ADDRESS", default_value = "127.0.0.1:8000")]
    address: SocketAddr,
    /// How many seconds a page's query can take before it's stopped and the API returns a 504.
    /// The default is below API Gateway's 30 s limit.
    #[arg(
        long,
        env = "FILEMANAGER_QUERY_TIMEOUT",
        default_value_t = 25,
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    query_timeout: u64,
}

#[derive(Debug, Clone)]
struct Buckets(Vec<Bucket>);

fn buckets(json: &str) -> Result<Buckets, String> {
    let buckets: Vec<Bucket> = serde_json::from_str(json).map_err(|error| error.to_string())?;
    if buckets.is_empty() {
        return Err("no buckets".to_string());
    }
    Ok(Buckets(buckets))
}

/// The defaults of the config in the environment.
#[derive(Debug, Clone)]
pub(crate) struct Defaults {
    pub(crate) aws_region: Option<String>,
    pub(crate) home: Option<PathBuf>,
    pub(crate) cores: u32,
    pub(crate) temp: PathBuf,
    /// Set when running as a Lambda function.
    pub(crate) lambda: Option<Lambda>,
}

/// The Lambda function this runs as.
#[derive(Debug, Clone)]
pub(crate) struct Lambda {
    /// The function's memory in MiB.
    pub(crate) memory: Option<u64>,
}

impl Defaults {
    pub(crate) fn from_environment() -> Self {
        let cores = std::thread::available_parallelism()
            .map_or(1, |cores| u32::try_from(cores.get()).unwrap_or(u32::MAX));
        Self {
            aws_region: std::env::var("AWS_REGION")
                .ok()
                .filter(|region| !region.is_empty()),
            home: std::env::var_os("HOME").map(PathBuf::from),
            cores,
            temp: std::env::temp_dir(),
            lambda: std::env::var_os("AWS_LAMBDA_RUNTIME_API").map(|_| Lambda {
                memory: std::env::var("AWS_LAMBDA_FUNCTION_MEMORY_SIZE")
                    .ok()
                    .and_then(|memory| memory.parse().ok()),
            }),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Config {
    pub(crate) buckets: Vec<Bucket>,
    pub(crate) duckdb: DuckDbConfig,
    pub(crate) mode: Mode,
    pub(crate) query_timeout: Duration,
}

/// How the Query API is served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A local server listening on an address.
    Server(SocketAddr),
    /// A Lambda function answering API Gateway events.
    Lambda,
}

impl Args {
    pub(crate) fn into_config(self, defaults: Defaults) -> Result<Config, String> {
        if defaults.lambda.is_some() && self.auto_install {
            return Err("--auto-install is only for running locally, not in Lambda".to_string());
        }
        let extension_directory = match (self.extension_directory, defaults.home) {
            (Some(directory), _) => directory,
            (None, Some(home)) => home.join(".duckdb").join("extensions"),
            (None, None) => {
                return Err(
                    "--extension-directory is needed when there's no home directory".to_string(),
                );
            }
        };

        let memory_limit = self.memory_limit.unwrap_or_else(|| {
            match defaults.lambda.as_ref().and_then(|lambda| lambda.memory) {
                Some(memory) => format!("{}MiB", memory * 3 / 4),
                None => "4GB".to_string(),
            }
        });
        let mode = match defaults.lambda {
            Some(_) => Mode::Lambda,
            None => Mode::Server(self.address),
        };

        Ok(Config {
            buckets: self.buckets.0,
            duckdb: DuckDbConfig {
                region: self
                    .region
                    .or(defaults.aws_region)
                    .unwrap_or_else(|| "ap-southeast-2".to_string()),
                memory_limit,
                threads: self.threads.unwrap_or(defaults.cores),
                temp_directory: self
                    .temp_directory
                    .unwrap_or_else(|| defaults.temp.join("filemanager-duckdb")),
                extension_directory,
                auto_install: self.auto_install,
            },
            mode,
            query_timeout: Duration::from_secs(self.query_timeout),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUCKETS: &str = r#"[
        {"bucket": "bucket-a", "account": "123456789012"},
        {"bucket": "bucket-b", "account": "210987654321", "archiveTiers": true}
    ]"#;

    fn defaults() -> Defaults {
        Defaults {
            aws_region: None,
            home: Some("/home/me".into()),
            cores: 8,
            temp: "/tmp".into(),
            lambda: None,
        }
    }

    fn parse_with(defaults: Defaults, args: &[&str]) -> Option<Config> {
        let args = ["filemanager-api"].iter().chain(args);
        Args::try_parse_from(args).ok()?.into_config(defaults).ok()
    }

    fn parse(args: &[&str]) -> Option<Config> {
        parse_with(defaults(), args)
    }

    #[test]
    fn buckets_are_json() {
        let config = parse(&["--buckets", BUCKETS]).unwrap();

        assert_eq!(
            config.buckets,
            [
                Bucket {
                    name: "bucket-a".into(),
                    account: "123456789012".into(),
                    archive_tiers: false,
                },
                Bucket {
                    name: "bucket-b".into(),
                    account: "210987654321".into(),
                    archive_tiers: true,
                },
            ]
        );
    }

    #[test]
    fn invalid_buckets_rejected() {
        for buckets in [
            "",
            "[]",
            "{}",
            r#"[{"bucket": "bucket-a"}]"#,
            r#"[{"name": "bucket-a", "account": "123456789012"}]"#,
        ] {
            assert!(parse(&["--buckets", buckets]).is_none(), "{buckets}");
        }
        assert!(parse(&[]).is_none());
    }

    #[test]
    fn defaults_reasonable() {
        let config = parse(&["--buckets", BUCKETS]).unwrap();

        assert_eq!(
            config.duckdb,
            DuckDbConfig {
                region: "ap-southeast-2".into(),
                memory_limit: "4GB".into(),
                threads: 8,
                temp_directory: "/tmp/filemanager-duckdb".into(),
                extension_directory: "/home/me/.duckdb/extensions".into(),
                auto_install: false,
            }
        );
        assert_eq!(config.mode, Mode::Server("127.0.0.1:8000".parse().unwrap()));
        assert_eq!(config.query_timeout, Duration::from_secs(25));
    }

    #[test]
    fn aws_region_is_default() {
        let defaults = Defaults {
            aws_region: Some("us-east-1".into()),
            ..defaults()
        };
        let config = parse_with(defaults, &["--buckets", BUCKETS]).unwrap();

        assert_eq!(config.duckdb.region, "us-east-1");
    }

    #[test]
    fn flags_override_defaults() {
        let config = parse(&[
            "--buckets",
            BUCKETS,
            "--region",
            "eu-west-1",
            "--memory-limit",
            "9GB",
            "--threads",
            "6",
            "--temp-directory",
            "/scratch",
            "--extension-directory",
            "/opt/extensions",
            "--auto-install",
            "--address",
            "0.0.0.0:9000",
            "--query-timeout",
            "10",
        ])
        .unwrap();

        assert_eq!(
            config.duckdb,
            DuckDbConfig {
                region: "eu-west-1".into(),
                memory_limit: "9GB".into(),
                threads: 6,
                temp_directory: "/scratch".into(),
                extension_directory: "/opt/extensions".into(),
                auto_install: true,
            }
        );
        assert_eq!(config.mode, Mode::Server("0.0.0.0:9000".parse().unwrap()));
        assert_eq!(config.query_timeout, Duration::from_secs(10));
    }

    fn lambda(memory: Option<u64>) -> Defaults {
        Defaults {
            lambda: Some(Lambda { memory }),
            ..defaults()
        }
    }

    #[test]
    fn lambda_memory_limit() {
        for (memory, memory_limit) in [
            (Some(2048), "1536MiB"),
            (Some(10240), "7680MiB"),
            (None, "4GB"),
        ] {
            let config = parse_with(lambda(memory), &["--buckets", BUCKETS]).unwrap();

            assert_eq!(config.duckdb.memory_limit, memory_limit, "{memory:?}");
            assert_eq!(config.mode, Mode::Lambda);
        }
    }

    #[test]
    fn memory_limit_overrides_lambda() {
        let config = parse_with(
            lambda(Some(2048)),
            &["--buckets", BUCKETS, "--memory-limit", "1GB"],
        )
        .unwrap();

        assert_eq!(config.duckdb.memory_limit, "1GB");
    }

    #[test]
    fn auto_install_rejected_in_lambda() {
        let args = ["--buckets", BUCKETS, "--auto-install"];

        assert!(parse_with(lambda(Some(2048)), &args).is_none());
        assert!(parse(&args).is_some());
    }

    #[test]
    fn extension_directory_needed() {
        let defaults = Defaults {
            home: None,
            ..defaults()
        };

        assert!(parse_with(defaults.clone(), &["--buckets", BUCKETS]).is_none());
        assert!(
            parse_with(
                defaults,
                &[
                    "--buckets",
                    BUCKETS,
                    "--extension-directory",
                    "/opt/extensions"
                ]
            )
            .is_some()
        );
    }
}
