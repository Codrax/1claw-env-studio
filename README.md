# 1claw-env-studio

See every environment variable of a [1Claw](https://1claw.co) vault side by side, across development, preview, staging and production. Spot what's missing or different, promote values from staging to prod with a clear diff, and run your app with the vars injected instead of keeping `.env` files around.

![Matrix](docs/screenshots/matrix.png)

## What it does

- **Matrix view.** One row per key, one column per environment of the vault (built-in and custom). Values are masked, click one to reveal it.
  - cells with the same value share a letter (**A**, **B**, ...), a green **=** means the same everywhere
  - a dashed **missing** box shows where a key isn't set
  - **shared** marks an org-wide variable linked to the vault
  - filter by *drift* or *missing*, or search keys
- **Edit in place.** Double-click a cell to change it, click a missing one to add it, right-click to remove it from one environment or delete the key everywhere. Add keys, create custom environments (empty or copied from another), delete them.
- **Promote.** Pick keys, copy their values from one environment to another (say staging to production). You see the exact diff first (add / change, old and new value if you want) and pick what goes.
- **Import a `.env` file** into an environment, from a path or pasted. It shows the diff before anything is written, and can also delete keys that aren't in the file. Shared org vars are never pruned.
- **Export as `.env`**, with a clear warning that it writes secrets to disk. The file is created `0600`.
- **Resolve preview.** What a process really gets for an environment (shared, then vault, then git branch overrides), with where each value comes from.
- **Org shared variables.** List them, link or unlink them to the vault, and see where the vault overrides them.
- **Doesn't break shared records.** In 1Claw one env var record can cover several environments. Changing the value for just one of them splits it off into its own record, so the others keep theirs. The edit dialog says so.

| | |
|---|---|
| ![Promote](docs/screenshots/promote.png) | ![Import](docs/screenshots/import.png) |
| Promote staging to production, with the diff | Import a .env file, preview first |
| ![Resolve](docs/screenshots/resolve.png) | ![Shared](docs/screenshots/shared.png) |
| Resolve, with a git branch override | Org shared vars, link / unlink |
| ![Missing](docs/screenshots/drift.png) | ![Edit](docs/screenshots/edit.png) |
| Only keys missing somewhere | Editing one environment of a shared record |

![Light theme](docs/screenshots/light.png)

*(screenshots use a fake local 1Claw server)*

## CLI

The same binary works from a terminal or CI:

```sh
env-studio vaults
env-studio envs shop-api                              # environments and var counts
env-studio diff shop-api staging production           # exit 1 if they differ
env-studio diff shop-api staging production --keys    # only check that the same keys exist
env-studio pull shop-api development -o .env          # resolved vars, file is 0600
env-studio push shop-api staging .env.staging --dry-run
env-studio push shop-api staging .env.staging --prune # also delete keys not in the file
env-studio run shop-api production -- npm start      # vars only live in the child's memory
```

`diff` never prints values unless you pass `--show-values`. `--ignore A,B` leaves keys out (like `DATABASE_URL`, which is supposed to differ). Exit codes: `0` same, `1` different, `2` error.

A CI check that production isn't missing anything staging has:

```yaml
- run: cargo install --git https://github.com/Codrax/1claw-env-studio --no-default-features
- run: env-studio diff shop-api staging production --keys --ignore OPENAI_API_KEY
  env:
    ONECLAW_API_KEY: ${{ secrets.ONECLAW_API_KEY }}
```

`--no-default-features` builds just the CLI, no graphics libraries needed.

The CLI uses `ONECLAW_API_KEY`, or the key saved with *Remember me* in the app. `ONECLAW_BASE_URL` overrides the API url.

## 1Claw endpoints it uses

| What | Endpoint |
|---|---|
| sign in | `POST /v1/auth/api-key-token` (or `agent-token` for `ocv_` keys) |
| vaults | `GET /v1/vaults` |
| environments | `GET /v1/vaults/{id}/environments` |
| new / delete custom environment | `POST /v1/vaults/{id}/environments`, `DELETE .../environments/{slug}` |
| list vars | `GET /v1/vaults/{id}/env-vars` |
| add a var | `POST /v1/vaults/{id}/env-vars` |
| change / split a var | `PATCH /v1/vaults/{id}/env-vars/{key}?environment=...` |
| remove a var | `DELETE /v1/vaults/{id}/env-vars/{key}?environment=...` |
| final values per environment | `GET /v1/vaults/{id}/env-vars/resolve?environment=...&git_branch=...` |
| org shared vars | `GET /v1/org/env-vars` |
| link / unlink | `POST /v1/org/env-vars/{id}/link`, `DELETE /v1/org/env-vars/{id}/links/{vault_id}` |

Sensitive values come back as `null` from the list endpoint, so the matrix takes them from `resolve`, which is also what `diff`, `pull` and `run` use.

## Building

```sh
cargo build --release
cargo build --release --no-default-features   # CLI only
```

Linux needs `libxkbcommon-dev libgl1-mesa-dev libwayland-dev` for the GUI.

```
src/
  envs.rs    .env parsing/writing, diff, promote/import, record splitting, matrix (unit tested)
  cli.rs     vaults / envs / diff / pull / push / run
  app.rs ui.rs  the GUI
  api.rs config.rs theme.rs  shared with the other 1claw-* apps
```

Settings live in `~/.config/env-studio/settings.json` (`0600`). Values are never stored there.

MIT licensed.
