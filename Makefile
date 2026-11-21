.PHONY: dev fresh test clippy build build-production

WATCH_DIRS := -w crates -w components -w ui -w app -w assets -w Cargo.toml
WATCH_EXTS := -e rs,toml,svg,webp,ttf,png,jpg
WATCHEXEC ?= $(shell command -v watchexec 2>/dev/null || ([ -x "$(HOME)/.cargo/bin/watchexec" ] && echo "$(HOME)/.cargo/bin/watchexec"))

dev:
	@test -n "$(WATCHEXEC)" || { \
		echo "Error: watchexec belum terpasang. Install dengan: cargo install watchexec-cli"; \
		exit 1; \
	}
	$(WATCHEXEC) -r $(WATCH_DIRS) $(WATCH_EXTS) -- cargo run

fresh:
	@cfg_home="$${XDG_CONFIG_HOME:-$$HOME/.config}"; \
	data_home="$${XDG_DATA_HOME:-$$HOME/.local/share}"; \
	cache_home="$${XDG_CACHE_HOME:-$$HOME/.cache}"; \
	state_home="$${XDG_STATE_HOME:-$$HOME/.local/state}"; \
	rm -rf \
		"$$cfg_home/hyperx-launcher" \
		"$$data_home/hyperx-launcher/runners" \
		"$$data_home/hyperx-launcher/prefixes" \
		"$$data_home/hyperx-launcher/runtime" \
		"$$data_home/hyperx-launcher/downloads" \
		"$$data_home/hyperx-launcher/active-session.json" \
		"$$data_home/umu/steamrt3" \
		"$$data_home/umu/steamrt4" \
		"$$cache_home/hyperx-launcher" \
		"$$state_home/hyperx-launcher"; \
	echo "Fresh reset complete: cleared launcher XDG and UMU runtime state."
	@$(MAKE) dev

test:
	cargo test --workspace

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

build:
	cargo build --workspace

build-production:
	cargo build --workspace --release
