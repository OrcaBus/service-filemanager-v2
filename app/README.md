# app

The Rust workspace for the v2 filemanager core.

| Crate                               | What it is                                                            |
| ----------------------------------- | --------------------------------------------------------------------- |
| [filemanager](filemanager/)         | The core library: the current state of S3, and the Query API over it. |
| [filemanager-api](filemanager-api/) | Runs the Query API as a Lambda function, or as a local server.        |

DuckDB is compiled from source, which needs a C++ toolchain and takes several minutes the first
time. To run the Query API locally, see [filemanager-api](filemanager-api/README.md).

## Commands

| Command        | What it does                                            |
| -------------- | ------------------------------------------------------- |
| `make install` | Fetches dependencies.                                   |
| `make build`   | Builds every crate.                                     |
| `make test`    | Runs the tests.                                         |
| `make check`   | Checks formatting and runs Clippy, failing on warnings. |
| `make fix`     | Formats the code and applies Clippy's fixes.            |

`make install`, `check`, `test` and `fix` are called by CI, so keep them.
