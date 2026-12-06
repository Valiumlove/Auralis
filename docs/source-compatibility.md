# Third-party source compatibility

This is an incremental source layer. It does not give scripts player, account,
application-object, Media Foundation or WASAPI handles. Native UI, queue and
lyric parsing remain application responsibilities.

## Evidence and script formats

The requested reference repository was cloned for inspection, not bundled into
the product. Inspected commit: `4b6ddafad26fed0b6cbe029a3cc8dcd7fd7e8cd7` in
`guoyue2010/lxmusic-`. Files under `V260907` were inspected as source code.

* `gdstudio音乐源 v1.0.1（仅支持网易）.js`: reads `globalThis.lx`, registers
  `EVENT_NAMES.request`, and sends `EVENT_NAMES.inited`. It advertises only
  `musicUrl` for its five platform keys. Its internal search does **not** export
  a search capability.
* `稳定版音源 v1.0.3.js`: also URL-only. It uses the third argument of the
  HTTP callback, while gdstudio uses `response.body`; the bridge supports both.
* `非常刀 v5.js`: `request` handler switches on `musicUrl`, `search`, `lyric`.
  Its manifest declares search for `wy`, `kw`, `mg`, `qs`, lyrics only for `qs`,
  and URL resolution for its declared platforms. Search takes
  `info.keyword`, `info.limit`; URL resolution takes `info.musicInfo` and
  `info.type`. A returned song can include `name`, `singer`, `albumName`, `id`,
  `source`, `interval`, and nested `meta` platform identifiers.
* `幻音音源 v3.js`: search is declared only for `mg`; other declared platforms
  supply URL resolution.
* `墨澜音乐源v2.3.0.js`: explicitly needs `lx.utils.crypto.md5`,
  `aesEncrypt`, and `lx.utils.buffer.bufToString`. These APIs are currently
  unsupported and fail with the exact missing API name. Initialization alone
  must not be reported as successful playback compatibility.
* `聚合API接口 (CF) v3.js`: initialization itself requests remote `init.conf`;
  loading a script can therefore require public-network access.

These scripts are event programs, not Node CommonJS modules. No `require` or
Node runtime is implied. Nonstandard actions `search` and `musicSearch` map to
the internal search capability only when declared by that platform. `musicUrl`,
`lyric`, and `pic` map to URL, lyrics and cover capabilities. Unadvertised
capabilities fail explicitly; they are not invented from internal functions.

### Native Auralis contract

Native format is separate: a script calls `auralis.register({...})` once.
Metadata fields are `id`, `name`, `version`, `description`, `domains`. Optional
functions are `search`, `get_song_detail`, `get_song_url`, `get_lyrics`,
`get_album`, `get_artist`, `get_cover`. Each receives a JSON-compatible params
object and returns a JSON-compatible value or Promise. HTTP uses
`await auralis.http(url, options)` and returns `{statusCode, headers, body}`.
The application adapter validates and normalizes these values.

## Runtime decision and limits

QuickJS via `rquickjs 0.15.0` was actually compiled on Windows with the installed
Rust toolchain before integration. It supports modern JavaScript/Promises
without exposing Node, filesystem or FFI by default. Its native memory, stack
and interrupt controls fit this worker better than embedding an entire browser.
Official implementation references:

* https://github.com/DelSkayn/rquickjs
* https://docs.rs/rquickjs/0.15.0/rquickjs/struct.Runtime.html
* https://github.com/DelSkayn/rquickjs/blob/master/core/src/runtime/base.rs
* https://github.com/DelSkayn/rquickjs/blob/master/core/src/context/ctx.rs

The current API drains jobs with `Ctx::drain_jobs`; old examples calling
`Runtime::execute_pending_job` do not compile with this version.

V8 was considered, but an engine alone still does not supply Node.js APIs, and
its larger embedding/distribution cost does not solve this contract problem.
Boa 0.22.0 was checked through its published Cargo metadata; it is a viable
Rust engine candidate but was not selected or claimed to have been probed.
Official alternatives: https://v8.dev/docs/embed and https://github.com/boa-dev/boa .

Each operation creates a fresh bounded child context; there is no JavaScript
state shared with another source or with application objects. Installed files
and settings persist; transient script caches do not persist between calls.
Each isolated worker operation executes on a dedicated `source-js` OS thread
with an explicit 8 MiB stack reservation; QuickJS's stack budget is 4 MiB,
below that reservation. Limits remain 32 MiB JS heap, a 12-second execution
deadline, 64 simultaneous timers, and a 2 MiB script/result budget. A
parent-owned network broker independently validates requests. The Windows
worker's Job Object still limits it to one process, 192 MiB process memory and
12 seconds CPU time; this is a resource boundary, not a claim that Job Objects
alone are a general Windows security sandbox.

Supported bridge: `lx.on(request)`, `lx.send(inited)`, `lx.request`, event names,
`env:'desktop'`, source API version `2.0.0`, `currentScriptInfo` including
`rawScript`, Promises and timers, quiet console methods. `lx.on` and `lx.send`
return Promises, including explicit rejections for unsupported events or invalid
handlers; the API version is not the desktop application's release number.
HTTP supports asynchronous callbacks
`(error, response, body)`, response status/headers/body, and cancellation before
dispatch. Update/config-view events do not launch arbitrary UI or execute remote
updates. Auralis manages updates from the recorded installation origin.

Not supplied: Node modules, filesystem, process, child processes, browser DOM,
WebView, arbitrary native extensions, LX crypto/buffer utilities, or binary
HTTP decoding. Scripts depending on these must report a concrete error rather
than claim full compatibility. JSON/text HTTP access is restricted by the
broker; there are no inherited account cookies or proxy credentials.

## Validation record

The isolated runtime probe compiled successfully on Windows. Unchanged real
gdstudio and 非常刀 scripts were evaluated and their actual manifests inspected.
Eight deterministic runtime tests cover declared capability detection, exact
song/quality forwarding, Promise/timer scheduling, missing Node globals, exact
missing-API errors, pre-dispatch request cancellation, allocation exhaustion,
an infinite loop interrupted at the configured 12-second deadline, and invalid
JSON results failing immediately rather than waiting for the deadline.

A scratch broker using the real unchanged 非常刀 script performed actual public
HTTP calls, not Mock responses:

* `wy` search: the remote CHKSZ search endpoint returned HTTP 404.
* `mg` search: a remote HTTP 200 response had no usable results for the query.
* `kw` search for 晴天: returned real song records including 晴天 / 周杰伦 /
  叶惠美, preserving nested platform metadata.
* `kw` URL resolution for that returned song: the script's gdstudio fallback
  returned HTTP 403, while later public endpoints succeeded and the script
  returned a Kuwo MP3 address. Expiring media addresses and response payloads
  are intentionally not copied into this document.
* Fetching bytes from the 晴天 media URL returned HTTP 410 Gone. This failure
  is preserved in the record; URL resolution did not prove playable audio.
* Three further candidates were checked with redirect following disabled.
  欢乐颂 / Ludwig van Beethoven returned HTTP 206, `audio/mpeg`, with an ID3
  header; 茉莉花 returned HTTP 206, `audio/x-flac`, with a `fLaC` header;
  a 帕赫贝尔卡农 result returned HTTP 206 with an ISO media `ftyp` header.
  Only a 128-byte range was read for each scratch media check.

The scratch probe demonstrates runtime compatibility and remote behavior. It
does not itself establish production-broker compatibility, audible playback,
lyrics/cover availability, or all-platform regression coverage. The opt-in
`tests/source_live.rs` checks the real application manager/worker/broker with a
pinned download, real media download, and a separate temporary registry/cache. Its execution result must
be recorded separately. Third-party endpoint availability is outside Auralis'
control; HTTP success and an URL-shaped string alone do not prove playable
audio. A script that strips word timing cannot have that timing reconstructed
by the compatibility layer. Original raw lyric formats should be forwarded to
the existing parser whenever actually supplied.

The first production-manager live-test attempt compiled but failed before
installation: this machine's DNS returned `198.18.0.0/15` benchmarking/fake-IP
addresses for the script host and an API host. The broker correctly rejected
those nonpublic answers. The scratch probe's success must not be substituted
for this failed production-path result. Do not disable private/special-address
checks to accommodate a local proxy; any resolver compatibility change must
still obtain and pin validated public destination addresses.

After adding the broker's narrow public-DNS compatibility path (retaining the
nonpublic-address block), the actual Windows application integration test
`lx_live_install_search_resolve_and_persist` **passed**. The test installed the
pinned unchanged real LX script through its HTTPS URL, initialized it inside the
Job-limited worker, searched for 欢乐颂 贝多芬, resolved a real media URL, and
downloaded 2,987,781 audio bytes through the production broker. The existing
Media Foundation/WASAPI player ran for two seconds at low volume; its playhead
advanced to 1.50 seconds with no decoder error, and its queue retained the plugin
track identity. Disabled-state persistence across a new manager instance,
reenabling, active selection and removal passed. Total test time: 14.10 seconds.
The registry and media cache were isolated temporary directories.

A separate real-local-file integration test also passed: import of unchanged
非常刀, sandbox-worker initialization, disable/reload persistence, and deletion.
This test performs no source HTTP calls. These results establish one actual
search/resolve/download/playback path, not universal third-party availability.

Additional real lyrics probes were unsuccessful: 非常刀's `qs` search returned
tracks with cover metadata, but its current H5 lyric response yielded the
script's `无歌词` error. 全豆要's `qsvip` lyric endpoints returned HTTP 404 for
both HTTPS and HTTP fallbacks. These failures must remain visible; do not claim
real source lyrics or word timings were verified from these probes.

### 2026-12-06: 独家音源 v8 (user-provided original file)

The unchanged 64,094-byte UTF-8 file has an LX-style name/version header and a
custom bytecode-VM-obfuscated body. Literal `inited` / `EVENT_NAMES` checks
incorrectly rejected it before execution. Header-bearing candidates now reach
the existing isolated worker; installation still requires a valid initialization
manifest and request handler. A computed-name LX regression passes, and a
header-bearing script throwing before initialization is not installed.

The first real-file attempt failed after 12.04 seconds
(`target/source-obfuscated-import-test.log`). Further bounded diagnostics found
the actual cause: the script's nested bytecode-VM/thunk execution exceeded the
512 KiB QuickJS stack, and also failed at a diagnostic 1 MiB budget. Its own
error handler caught the resulting `RangeError: stack overflow`, logged an
initialization failure, and never sent `inited`; Auralis therefore waited until
the initialization deadline. This was not established as a missing Node,
browser or crypto API. Evidence is retained in `target/source-v8-trace.log`,
`target/source-v8-stack1m-trace.log` and `target/source-v8-stack4m-trace.log`.

The fix uses a dedicated worker-operation OS thread with an 8 MiB stack
reservation and a bounded 4 MiB QuickJS stack. The 32 MiB heap, 12-second
execution deadline, Job Object's 192 MiB memory/12-second CPU limits and network
restrictions remain unchanged. Temporary tracing and the diagnostic Promise
rejection tracker are not part of the final runtime. Separately verified LX
contract corrections retain Promise returns for `lx.on` / `lx.send` and API
version `2.0.0`.

The unchanged original, now named `独家音源-v8 (2).js`, has SHA-256
`4FAA246E52A78D8E3A26989A05F49BE1CBB83C703FC0BE797E9F1D438CDB27A3`.
After the fix, the normal `SourceManager` / isolated-worker integration test
**passed**: import, initialization, disabling, manager reload/persistence and
removal completed in 0.18 seconds. Evidence:
`target/source-v8-real-import-fixed.log`; reproduction uses
`AURALIS_TEST_LX_FILE` and the existing ignored
`lx_real_file_worker_and_persistence` test. The actual manifest declares only
`get_song_url` (LX `musicUrl`) across six platform keys, including `local`.
This verifies installation and manifest compatibility, not successful remote
URL resolution or playback for this source. It does not declare script search
or lyrics; any existing catalog fallback must not be reported as a capability
exported by this script. No user source file, embedded configuration or source
credentials are copied into the repository.
