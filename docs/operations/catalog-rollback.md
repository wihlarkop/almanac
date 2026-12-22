# Catalog Reload and Rollback

The catalog has no database and no snapshot store. Git holds every revision, the filesystem under `DATA_DIR` holds the selected one, and the server holds one validated snapshot in memory. Rolling back means putting a known-good revision of `providers/`, `models/` and `aliases.yaml` back under `DATA_DIR`, then reloading or restarting.

## What the server accepts

Startup and `SIGHUP` reload use the same loader. The load fails as a whole when any of these is true:

- `providers/`, `models/` or `aliases.yaml` is missing, or either directory has no `.yaml` files
- a directory or file cannot be listed, read or parsed, including duplicate YAML keys
- `aliases.yaml` has no top-level `aliases` key, its value is not a mapping, or an alias target is not a string
- a provider id does not match its filename, or a model does not match `models/<provider>/<id>.yaml`
- a provider id, or a provider and model id pair, is defined twice
- a model references an unknown provider, or its `replacement` does not match exactly one model
- an alias target does not match exactly one model, or an alias has the same name as a model id

An `aliases:` key with no value is accepted and means zero aliases, so check `total_aliases` after a reload.

The same model id under two different providers is accepted, and the API reports such an id as ambiguous. This is the one place where the server is deliberately more permissive than the repository validator, which requires globally unique model ids.

An alias target or replacement must be an unqualified model id that belongs to exactly one provider in the complete catalog. An id shared by several providers is rejected, and the error lists the candidates. A `provider/model-id` target is rejected by the server and by the validator.

These checks run on the complete catalog under `DATA_DIR`, before catalog scoping. A scope that hides the target of an alias or replacement is therefore valid. A broken record fails the load even if the scope would have hidden it.

These checks cover identity and references only. The validator (`cargo run -p almanac-validator`) also enforces JSON Schema, source, date, lifecycle and pricing rules. Run it before deploying catalog files that did not pass repository CI.

| Situation | Result |
|---|---|
| Invalid catalog at startup | The process exits with an error and never serves requests |
| Invalid catalog at reload | The previous snapshot keeps serving, `catalog reload failed` is logged with the cause |
| Reload takes longer than 30 seconds | The previous snapshot keeps serving and the late result is discarded |
| Valid catalog at reload | The new snapshot replaces the old one in a single step, requests already in progress finish on the snapshot they started with |

## Before every catalog change

Record the identity that is currently serving, together with the Git commit under `DATA_DIR`:

```bash
curl -s http://localhost:8080/api/v1/catalog/version
git -C "$DATA_DIR" rev-parse HEAD
```

Keep `data.catalog_revision` and the commit. They are what you compare against after a rollback.

## Roll back a Git checkout

Use this when `DATA_DIR` is a clone of the repository, for example on a VPS or mounted into the container.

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

   A reload that runs while files are still being replaced can read a mixture of old and new files. Broken references in such a mixture are rejected, but a mixture that is internally consistent cannot be detected. If a reload may have overlapped a file update, send `SIGHUP` again after the update has finished.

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
