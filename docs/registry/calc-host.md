# OpenCalc document host

Stores spreadsheets, serves the editor, and hands out the signed tokens the
collaboration server checks. It is one of the three pieces of a working
editor, not the whole of it: co-editing, and opening a document at all, go
through `casualoffice/calc`.

**Alpha.** It is also, by its own description, the *demo* integrator: a real
deployment usually keeps documents in its own system and talks to
`casualoffice/calc` directly, or installs OpenCalc into Nextcloud or SharePoint
through `casualoffice/wopi`. It is published because a first five minutes that
needs a source checkout is a worse first five minutes.

## Run the whole thing

The compose file in the repository is the whole thing — this image, the
collaboration server, and the proxy that puts the editor and the collaboration
socket on **one origin**, which browsers require:

```sh
git clone https://github.com/CasualOffice/opencalc && cd opencalc
cp .env.example .env       # then change OPENCALC_SHARED_SECRET
docker compose up --build
```

It builds from the checkout, so it matches the source you cloned.

This image on its own serves the editor, storage, upload and download, but the
editor opens every document over the collaboration socket. With nothing
answering `/collab` on the same origin it stays on *connecting*:

```sh
docker run -p 8080:8080 \
  -e OPENCALC_SHARED_SECRET="a secret of at least 16 bytes" \
  -v opencalc-documents:/data \
  casualoffice/calc-host
```

## What it does

Upload, create, open, save, download, and keep versions. Documents are written
**atomically** — beside the target and renamed — so a crash mid-save leaves the
previous version rather than half a file. Formats: `.xlsx`, `.ods`, `.csv`,
`.tsv`, `.psv`, each saved back in the format it arrived as.

## Settings worth knowing

| | |
| --- | --- |
| `OPENCALC_SHARED_SECRET` | Signs the tokens the collaboration server checks. At least 16 bytes. |
| `OPENCALC_COLLAB_WS` | Where the *browser* opens the collaboration socket. Unset, it is the page's own origin plus `/collab`. |
| `OPENCALC_HOST_INTERNAL` | What the collaboration server calls this host. Defaults to `http://host:8080`. |
| `OPENCALC_STORE` | Where documents live, `/data` by default. Mount it, or they go when the container does. |

Full list: `docs/65-RUNNING-IT.md` in the repository.

## Tags

`X.Y.Z` is immutable. `latest` moves, and never to a prerelease. Images are
published from a `server-vX.Y.Z` release tag, not from every commit, so the
newest tag here can be behind the repository's default branch. Built for
`linux/amd64` and `linux/arm64`, with a build provenance attestation naming the
repository, workflow and commit that produced them.

## Source and licence

<https://github.com/CasualOffice/opencalc> — Apache-2.0.
