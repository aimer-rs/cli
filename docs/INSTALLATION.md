[← Back to README](../README.md)

# Installation

## Prerequisites

Before using `aimer`, ensure you have a standard Rust toolchain installed:

- **Rust**: Rust compiler (`rustc`) and package manager (`cargo`).
- **Rustup**: For managing cross-compilation targets.

Run `aimer doctor` after installation to verify platform dependencies and receive tailored setup commands.

---

## From Source

Clone the repository and install the binary into your Cargo binary directory (`~/.cargo/bin`):

```bash
git clone https://github.com/Cottons29/aimer_cli.git
cd aimer_cli
cargo install --path .
```

The default build includes the `aimer mcp` server. Pass `--no-default-features`
for a lightweight CLI build without MCP:

| Feature | Adds |
| --- | --- |
| `mcp` (default) | The `aimer mcp` server. |

```bash
cargo install --path . --no-default-features
```

Verify the installation:

```bash
aimer --version
```

---

## Enable Shell Completions

Generate and install completions for your active shell:

```bash
# For Zsh
aimer completions zsh --install

# For Bash
aimer completions bash --install

# For Fish
aimer completions fish --install
```
