.PHONY: install build test check fix lint lint-fix clippy clean

install:
	@cargo fetch

build:
	@cargo build --all-targets --all-features

test:
	@cargo test --all-targets --all-features

lint:
	@cargo fmt --check

lint-fix:
	@cargo fmt

clippy:
	@cargo clippy --all-targets --all-features -- -D warnings

check: lint clippy

fix: lint-fix
	@cargo clippy --fix --allow-dirty --allow-staged --all-targets --all-features

clean:
	@cargo clean
