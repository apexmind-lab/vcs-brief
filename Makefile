.PHONY: test lint format build run e2e

build:
	cargo build

format:
	cargo fmt

lint:
	cargo fmt --check && cargo clippy --all-targets -- -D warnings

test:
	cargo test --lib --bins && cargo test --test ansi --test integration_git --test integration_pr --test skill_pack_docs --test release_workflows

e2e:
	cargo test --test e2e_cli

run:
	cargo run -- $(ARGS)
