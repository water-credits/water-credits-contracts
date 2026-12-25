CONTRACTS = credit_token project_registry mrv_oracle retirement_registry governance

.PHONY: build test lint fmt

build:
	stellar contract build --out-dir target/wasms

test:
	cargo test --workspace -- --nocapture

lint:
	cargo clippy --workspace -- -D warnings

fmt:
	cargo fmt --check
