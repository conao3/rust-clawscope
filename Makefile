.PHONY: check fmt clippy test build package

check:
	nix fmt -- --ci
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked
	cargo build --locked
	cargo package --locked --allow-dirty

fmt:
	nix fmt

clippy:
	cargo clippy --locked --all-targets -- -D warnings

test:
	cargo test --locked

build:
	cargo build --locked

package:
	cargo package --locked --allow-dirty
