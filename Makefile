.PHONY: check fmt generate prove check-generated clippy test build package

check:
	nix fmt -- --ci
	$(MAKE) prove
	$(MAKE) check-generated
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked
	cargo build --locked
	cargo package --locked --allow-dirty

fmt:
	nix fmt

generate:
	leanfran generate

# Checks the theorems, and that no broken version of a definition satisfies them all.
prove:
	cd lean && lake build --wfail

check-generated:
	mkdir -p target
	rm -rf target/generated.committed
	cp -r src/generated target/generated.committed
	leanfran generate
	diff -r target/generated.committed src/generated

clippy:
	cargo clippy --locked --all-targets -- -D warnings

test:
	cargo test --locked

build:
	cargo build --locked

package:
	cargo package --locked --allow-dirty
