# Catalog Reload and Rollback

The catalog has no database and no snapshot store. Git holds every revision, the filesystem under `DATA_DIR` holds the selected one, and the server holds one validated snapshot in memory. Rolling back means putting a known-good revision of `providers/`, `models/` and `aliases.yaml` back under `DATA_DIR`, then reloading or restarting.

## What the server accepts

Startup and `SIGHUP` reload use the same loader. The load fails as a whole when any of these is true:

- `providers/`, `models/` or `aliases.yaml` is missing, or either directory has no `.yaml` files
- `providers/`, `models/`, `aliases.yaml` or anything below them is a symlink, a Windows junction or other reparse point, or a special file such as a FIFO. Only `DATA_DIR` itself may be a symlink
- a YAML file is in the wrong place or has the wrong extension. Records are accepted only at `providers/<id>.yaml` and `models/<provider>/<id>.yaml`, so `.yml`, `.YAML` and other depths fail. Files that are not YAML are ignored
- a directory or file cannot be listed, read or parsed, including duplicate YAML keys
- catalog files changed while they were being read, or Git holds `index.lock` for the working tree that contains `DATA_DIR`
- `aliases.yaml` has no top-level `aliases` key, its value is not a mapping, or an alias target is not a string
- a provider id does not match its filename, or a model does not match `models/<provider>/<id>.yaml`
- a provider id, or a provider and model id pair, is defined twice
- a model references an unknown provider, or its `replacement` does not match exactly one model
- an alias target does not match exactly one model, or an alias has the same name as a model id
- an alias points to a retired model, or a `-latest` alias points to a model that is not active
- a deprecating, deprecated or retired model has neither `replacement` nor `replacement_absence`, or `replacement_absence` contradicts the lifecycle status
- lifecycle dates are out of order, or a parameter is in two conflicting lists
- the `decisions` endpoint family and `decision_api.native` disagree, or `pricing_state` contradicts the recorded prices
- a provider or source URL is not an http(s) URL

The server reads the files up to three times, half a second apart, before it reports a missing, unreadable, misplaced or changing file. YAML and catalog rule errors are reported without a retry.

An `aliases:` key with no value is accepted and means zero aliases, so check `total_aliases` after a reload.

The same model id under two different providers is accepted, and the API reports such an id as ambiguous. The repository validator is stricter here and requires globally unique model ids.

An alias target or replacement must be an unqualified model id that belongs to exactly one provider in the complete catalog. An id shared by several providers is rejected, and the error lists the candidates. A `provider/model-id` target is rejected by the server and by the validator.

These checks run on the complete catalog under `DATA_DIR`, before catalog scoping. A scope that hides the target of an alias or replacement is therefore valid. A broken record fails the load even if the scope would have hidden it.

The validator (`cargo run -p almanac-validator`) applies the same path rules and additionally enforces rules that the server does not check:

- JSON Schema, including unknown or misspelled fields, missing nullable fields, id, date and currency patterns, allowed modality and primitive values, and numeric minimums
- an official source for every model with `confidence: official`
- detailed `pricing_offers` rules, such as rates, meters, qualifiers, tier overlap and the scope of free offers

Run it before deploying catalog files that did not pass repository CI. The detection of concurrent changes exists only in the server.

Kubernetes ConfigMap and Secret volumes expose files as symlinks, so they cannot be used as `DATA_DIR`. Copy the files into a regular directory or volume first.

| Situation | Result |
|---|---|
| Invalid catalog at startup | The process exits with an error and never serves requests |
| Invalid catalog at reload | The previous snapshot keeps serving, `catalog reload failed` is logged with the cause |
| Reload takes longer than 30 seconds | The previous snapshot keeps serving and the late result is discarded |
| Valid catalog at reload | The new snapshot replaces the old one in a single step, requests already in progress finish on the snapshot they started with |

## Before every catalog change

Record the identity that is currently serving:

```bash
curl -s http://localhost:8080/api/v1/catalog/version
```

Keep `data.catalog_revision` together with the Git commit that the catalog files came from. They are what you compare against after a rollback.

## Recommended: switch between release directories

Keep each catalog revision in its own directory and make `DATA_DIR` a symlink to the active one. The server resolves the link once per load and reads everything from that directory, so a load sees one complete revision even if the link is switched at the same moment.

```text
/srv/almanac/
  current -> releases/<commit>
  releases/<commit>/providers/  models/  aliases.yaml
```

Start the server with `DATA_DIR=/srv/almanac/current`. Keep the releases outside any Git working tree, and never edit a release directory after it has been activated.

1. Export the wanted commit under a temporary name, then rename it. An interrupted export never gets the final name.

   ```bash
   set -euo pipefail
   cd /srv/almanac
   mkdir -p releases/<commit>.tmp
   git -C <clone> archive <commit> providers models aliases.yaml | tar -x -C releases/<commit>.tmp
   mv -T releases/<commit>.tmp releases/<commit>
   ```

2. Switch the link with a rename and reload.

   ```bash
   ln -s releases/<commit> current.tmp
   mv -T current.tmp current
   kill -HUP <almanac-pid>
   ```

   `mv -T` (GNU coreutils) replaces the link in one step. `ln -sfn` does not, because it removes the old link first.

3. [Confirm the result](#confirm-the-result) before you delete older releases.

To roll back, repeat steps 2 and 3 with the previous release directory. If the reload fails, the server keeps the previous snapshot in memory, but a restart would read the new target. Point `current` back to the last good release in that case.

### Docker

A bind mount is resolved when the container starts. With `-v /srv/almanac/current:/data`, the container stays on the release that was active at that time, and switching the link on the host has no effect until the container is started again.

Mount the parent directory instead, so that the link is resolved inside the container on every load:

```bash
docker run -d --name almanac -p 8080:8080 \
  -v /srv/almanac:/srv/almanac:ro \
  -e DATA_DIR=/srv/almanac/current \
  ghcr.io/wihlarkop/almanac:vX.Y.Z

docker kill --signal=HUP almanac
```

The link must be relative, as in step 2, or its absolute target must exist at the same path inside the container.

## Alternative: update a Git checkout in place

Use this only when `DATA_DIR` is itself a clone of the repository. Files are replaced one by one, so this method depends on the detection described in step 4.

1. Find the known-good commit.

   ```bash
   git -C "$DATA_DIR" log --oneline -- providers models aliases.yaml
   ```

2. Restore the catalog paths to it.

   ```bash
   git -C "$DATA_DIR" restore --source=<good-commit> --staged --worktree -- providers models aliases.yaml
   ```

   Do not use `git checkout <good-commit> -- providers models aliases.yaml`. It leaves behind files that were added after that commit, so the result is a mixture of two revisions.

3. Check for leftovers. Untracked files are loaded too, and Git does not remove them for you.

   ```bash
   git -C "$DATA_DIR" status --short -- providers models aliases.yaml
   git -C "$DATA_DIR" diff --stat <good-commit> -- providers models aliases.yaml
   ```

   The second command must print nothing, and the first must not list any `??` entries.

4. Wait until the Git command has finished, then reload or restart.

   ```bash
   kill -HUP <almanac-pid>
   # or, for a container with DATA_DIR mounted
   docker kill --signal=HUP almanac
   ```

   The server reads all files twice and checks for `index.lock` between the two reads. It rejects the load if a file differs or Git is still working. This does not cover every case:

   - An update without a Git lock, for example with `rsync` or an editor, that pauses between two files while the server reads can still be loaded as an internally consistent mixture. The same applies between the separate steps of a multi-step Git operation such as a rebase.
   - If only the working tree is mounted into a container and `.git` points to a path that does not exist there, the lock cannot be seen.

   Only the switch between release directories excludes these cases. If a reload may have overlapped a file update, send `SIGHUP` again after the update has finished. A crashed Git process can leave `index.lock` behind, which blocks every load until you remove it. The error message names the file.

`SIGHUP` is available on Unix only. On Windows, restart the server.

To make the rollback permanent, revert the faulty commit in the repository through a normal pull request. Otherwise the next deployment brings it back.

## Roll back a published image

The published image contains its catalog, so there are no files to change inside it. Redeploy the previous immutable tag or digest:

```bash
docker pull ghcr.io/wihlarkop/almanac:vX.Y.Z
```

This also rolls back the server binary. A different server build can compute a different `catalog_revision` for the same files, so compare against a value recorded from that same image.

## Confirm the result

```bash
curl -s http://localhost:8080/api/v1/catalog/version
curl -s -o /dev/null -D - http://localhost:8080/api/v1/models | grep -i x-catalog-revision
```

- `catalog_revision` must equal the value recorded while the known-good commit was serving. This holds for the same server build and the same catalog scope.
- `generation` and `loaded_at` change on every successful reload, even when the content is identical. If neither changed after `SIGHUP`, the reload did not succeed, so check the logs.
- The `X-Catalog-Revision` header on ordinary API responses must show the same revision.
- With several replicas, reload each one and compare `catalog_revision` across them. Ignore `generation`, which is specific to one process.

If `RUST_LOG` is set, include `server=info`. Startup and reload messages use the log target `server`, so a filter such as `almanac_server=info` alone hides them.

See [Catalog Identity Contract](../contracts/w7-catalog-identity.md) for the exact meaning of each field.

## Caches

The response cache needs no manual flush, in memory or in Redis. Every key contains the snapshot generation and the catalog hash, and each request uses one snapshot for its cache key, its body and its headers. Returning to an earlier revision creates a new generation, so entries from before the rollback are not reused. Old entries expire after `CACHE_TTL_SECS`.

Browsers and shared proxies outside Almanac can keep ordinary catalog responses for up to 5 minutes, plus 1 minute of stale-while-revalidate. `/api/v1/catalog/version` is sent with `Cache-Control: no-store`, so use it to confirm a rollback.

## Scope and rollback

The catalog scope, including the contents of `CATALOG_SCOPE_FILE`, is read once at startup. Changing it needs a restart. If the restored revision does not contain a provider or model named in the scope, the load fails with `catalog scope references unknown provider` or `catalog scope references unknown model`. Adjust the scope and restart.
