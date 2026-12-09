# Sender side of a Wayland connection: grouping of messages and file descriptors (libwayland 1.26.0, Mutter 51.0, Chromium)

Sources read, and how they are cited below:

- **WL** = libwayland tag `1.26.0`, commit `87cc8a8728a923fc57938faa81ba0e74f34ecdc7`, shallow clone at `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/research-src/wayland-1.26.0`. Upstream: https://gitlab.freedesktop.org/wayland/wayland/-/tree/1.26.0 . System packages `libwayland-client0` / `libwayland-server0` are `1.26.0-1` (dpkg).
- **MU** = local tree `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/mutter-51.0` (`meson.build:2` says `version: '51.0'`).
- **CR** = local sparse Chromium clone `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/chromium`, HEAD `a7d5e5cbac5358345f601c2d01cf3b78e7ef9096` (2026-12-05); files missing from the sparse clone were read at the same commit from https://chromium.googlesource.com/chromium/src/+/a7d5e5cbac5358345f601c2d01cf3b78e7ef9096/ .

Marks: `[read: file:line @version]` = read in source; `[inferred]` = my conclusion from what I read; `[from memory]` = not verified in this research.

## Wayland wire-format specification: how fds relate to messages

### Takeaway
The spec fixes only the ORDER of fds (same order as messages and as `fd` arguments within a message); it explicitly leaves the position of the ancillary data in the byte stream unspecified and says fds "may arrive earlier or later than the corresponding data bytes". There is no per-message fd boundary on the wire.

### Cited Findings
- Exact wording [read: doc/book/src/Protocol.md:115-128 @WL]:
  > fd: The file descriptor is not stored in the message buffer, but in the ancillary data of the UNIX domain socket message (msg_control).
  >
  > The protocol does not specify the exact position of the ancillary data in the stream, except that the order of file descriptors is the same as the order of messages and `fd` arguments within messages on the wire.
  >
  > In particular, it means that any byte of the stream, even the message header, may carry the ancillary data with file descriptors.
  >
  > Clients and compositors should queue incoming data until they have whole messages to process, as file descriptors may arrive earlier or later than the corresponding data bytes.

  — [Protocol.md @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/doc/book/src/Protocol.md); published at [wayland.freedesktop.org/docs/book/Protocol.html](https://wayland.freedesktop.org/docs/book/Protocol.html) and [docs/html/ch04.html](https://wayland.freedesktop.org/docs/html/ch04.html) (both returned HTTP 200; on the published pages I only pattern-matched the sentences "ancillary data of the UNIX domain socket message (msg_control)." and "may carry the ancillary data with file descriptors.", not the full paragraph).
- "The file descriptor must be open and valid on send. It is not possible to pass a null value." [read: doc/book/src/Message_XML.md:345-346 @WL] — [Message_XML.md](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/doc/book/src/Message_XML.md)
- Message header: second word's upper 16 bits = message size in bytes incl. header (min 8), lower 16 = opcode [read: doc/book/src/Protocol.md:76-77 @WL]. The header has no fd count. Argument types are "inferred implicitly from the xml specification" [read: Protocol.md:81-82 @WL] — [Protocol.md](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/doc/book/src/Protocol.md)

### Inferences
- [inferred] A protocol-agnostic proxy can find message byte boundaries (size in header) but the spec gives it no way to learn how many fds a message consumes; only the XML signature does.
- [inferred] The spec sentence "earlier or later" is wider than what libwayland's receiver tolerates (see the incoming-side section: libwayland does not wait for a late fd).

### Gaps
- Did not determine in which release the "does not specify the exact position" paragraph was added (shallow clone, no blame).

## libwayland 1.26.0 `src/connection.c`: buffering and sending of messages and fds

### Takeaway
Bytes and fds are queued in two independent ring buffers (`out`, `fds_out`) with no record of which fd belongs to which message. One flush sends up to 28 queued fds with the FIRST `sendmsg` of the flush, together with all queued bytes; fds are queued before their message's bytes, so a buffer-full flush sends the new message's fds together with the bytes of EARLIER messages. I found no path where the sender emits an fd after its message's bytes.

### Cited Findings
All in [src/connection.c @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/src/connection.c) unless noted.

Data structures and constants
- `struct wl_connection { struct wl_ring_buffer in, out; struct wl_ring_buffer fds_in, fds_out; int fd; int want_flush; }` [read: connection.c:69-74 @WL]. Four independent ring buffers; nothing links an fd to a message.
- `#define MAX_FDS_OUT 28`, `#define CLEN (CMSG_LEN(MAX_FDS_OUT * sizeof(int32_t)))` [read: connection.c:66-67 @WL].
- `WL_BUFFER_DEFAULT_SIZE_POT 12`, `WL_BUFFER_DEFAULT_MAX_SIZE (1 << 12)` = 4096 [read: src/wayland-private.h:50-51 @WL]; `WL_MAX_MESSAGE_SIZE 4096` [read: src/wayland-util.h:99 @WL]; `WL_CLOSURE_MAX_ARGS 20` [read: src/wayland-private.h:49 @WL].

Queuing one message (`wl_closure_send` / `wl_closure_queue`)
- Order inside `wl_closure_send`: first `copy_fds_to_connection()`, then `serialize_closure()`, then `wl_connection_write()` [read: connection.c:1431-1461 @WL]. `wl_closure_queue` is the same but ends in `wl_connection_queue()` [read: connection.c:1464-1494 @WL]. So a message's fds enter `fds_out` BEFORE its bytes enter `out`.
- `copy_fds_to_connection()` walks the signature and calls `wl_connection_put_fd()` for each `WL_ARG_FD` argument, in argument order [read: connection.c:1259-1284 @WL]. `serialize_closure()` skips fd arguments entirely (`if (arg.type == WL_ARG_FD) continue;`), so an fd argument occupies zero bytes in the message [read: connection.c:1358-1359 @WL].
- The fds queued are dups made at marshal time (`wl_os_dupfd_cloexec`) [read: connection.c:849-856 @WL]; after a successful `sendmsg` the local dups are closed by `close_fds(&connection->fds_out, MAX_FDS_OUT)` [read: connection.c:501, 336-353 @WL].
- `wl_connection_put_fd()`: if `fds_out` already holds >= 28 fds (`ring_buffer_size(&connection->fds_out) >= MAX_FDS_OUT * sizeof fd`), set `want_flush = 1` and call `wl_connection_flush()`; a failing flush is ignored when `errno == EAGAIN`; then the fd is appended [read: connection.c:624-637 @WL].
- `wl_connection_queue()`: if `ring_buffer_size(&connection->out) + count > WL_BUFFER_DEFAULT_MAX_SIZE` (4096), set `want_flush = 1` and call `wl_connection_flush()` (EAGAIN ignored) BEFORE appending the new message's bytes [read: connection.c:581-603 @WL]. Source comment: "We want to try to flush when the buffer reaches the default maximum size even if the buffer has been previously expanded." [read: connection.c:585-592 @WL]. The threshold is the compile-time constant 4096, not the configured max buffer size.
- `wl_connection_write()` = `wl_connection_queue()` + `want_flush = 1` [read: connection.c:569-579 @WL]. `wl_closure_queue` does not set `want_flush`.

Flushing (`wl_connection_flush`) [read: connection.c:446-509 @WL]
- Returns 0 immediately if `!want_flush`.
- Loop `while (ring_buffer_size(&connection->out) > 0)`:
  - `build_cmsg(&connection->fds_out, cmsg, &clen)` copies min(queued, 28) fds into ONE `SCM_RIGHTS` cmsg [read: connection.c:391-411 @WL].
  - If `clen >= CLEN` (i.e. 28 fds in this cmsg), the iov is exactly ONE byte (`iov[0].iov_len = 1`); otherwise the iov is the whole content of `out` (`ring_buffer_get_iov`, 1 or 2 iovecs because of ring wrap) [read: connection.c:463-484 @WL]. Source comment: "This is why we send only a single byte here, to ensure all file descriptors are sent before the bytes are cleared out." [read: connection.c:471-473 @WL].
  - `sendmsg(connection->fd, &msg, MSG_NOSIGNAL | MSG_DONTWAIT)`, retried on EINTR; on other error return -1 (fds stay queued) [read: connection.c:493-499 @WL].
  - After success: `close_fds(&connection->fds_out, MAX_FDS_OUT)` drops up to 28 fds from `fds_out`; `connection->out.tail += len` (partial writes are handled by looping) [read: connection.c:501-503 @WL].
- So within one flush: sendmsg #1 carries the first <=28 fds. If exactly 28 or more were queued, sendmsg #1 carries only 1 byte, each further full group of 28 fds again rides on 1 byte, and the first sendmsg with <28 fds carries all remaining bytes. With fewer than 28 fds queued (the normal case) it is one sendmsg: all bytes + all fds, unless the kernel accepts only part of the bytes, in which case the remaining bytes follow in fd-less sendmsg calls [read: same lines; the multi-call consequences are a direct reading of the loop].
- The loop ends when `out` is empty; fds still in `fds_out` then stay queued for the next flush [read: loop condition connection.c:460 @WL].

Example from the task (4 messages, 16 fds queued, one flush): one `sendmsg` with the bytes of all 4 messages and one `SCM_RIGHTS` cmsg with the 16 fds in message/argument order [inferred from the code above; 16 < 28].

### Inferences
- [inferred] Fds EARLIER than their message bytes — yes, by construction, in three cases:
  1. Buffer-full flush: message N's fds are put into `fds_out` first (connection.c:1438), then `wl_connection_queue` finds `out` + N > 4096 and flushes (connection.c:593-596). That sendmsg carries the bytes of messages 1..N-1 and the fds of messages 1..N. Message N's bytes go out in a later sendmsg.
  2. 28-fd case: the 28 fds ride on the single first byte of `out`; fds of later messages in the buffer arrive with byte 0 of the first message.
  3. Partial `sendmsg` (socket buffer full): all fds in the cmsg belong to the call that transmitted only the first part of the bytes.
- [inferred] Fds LATER than their message bytes — not produced by this sender. Fds are always attached to the earliest bytes of a flush, and fds are queued before the bytes of their own message. Even when `fds_out` exceeds 28 (only possible when the flush in `wl_connection_put_fd` failed with EAGAIN), 28 fds are consumed per stream byte while a message has at least 8 bytes and at most 20 arguments (`WL_CLOSURE_MAX_ARGS`), so fd k always leaves no later than a byte preceding the end of its message.
- [inferred] Within one flush the fd grouping carries no per-message information at all: the cmsg is a flat prefix of the fd queue.
- [inferred] The only sender-side per-message property is ORDER: `fds_out` is FIFO and filled in message order, argument order.

### Gaps
- Kernel behaviour for `SCM_RIGHTS` on `AF_UNIX` stream sockets (which received byte the fds are attached to, whether `recvmsg` merges data across fd-carrying segments) was not read. [from memory] the fds are attached to the skb of the `sendmsg` that carried them and a `recvmsg` does not read past such a segment boundary into another fd-carrying one; verify in `net/unix/af_unix.c` before relying on it.
- The code comment at connection.c:475-477 mentions "224 (8 bytes * MAX_FDS_OUT = 224) file descriptors"; I did not research the history/issue behind the 1-byte send.

## When do libwayland-server and libwayland-client flush; can anything force one sendmsg per message

### Takeaway
libwayland never flushes on its own except when the 4096-byte or 28-fd threshold is hit; all other flushes are explicit calls by the application (`wl_display_flush` on the client; `wl_display_flush_clients` / `wl_client_flush` / writable-socket callback on the server). No API, environment variable or build option produces one sendmsg per message; the buffer-size APIs only raise the maximum and cannot go below 4096.

### Cited Findings
Server ([src/wayland-server.c @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/src/wayland-server.c))
- `wl_connection_flush` is called at exactly three places in wayland-server.c: `wl_client_connection_data` on `WL_EVENT_WRITABLE` (:389-398), `wl_client_flush` (:532-536), `wl_display_flush_clients` (:1747-1763) [read: rg over the file, lines as given @WL].
- `wl_display_flush_clients` loops over all clients, calls `wl_connection_flush`; on EAGAIN it arms `WL_EVENT_WRITABLE` on the client fd, on other error destroys the client [read: wayland-server.c:1747-1763 @WL].
- `wl_display_run` calls `wl_display_flush_clients(display)` before every `wl_event_loop_dispatch(display->loop, -1)` [read: wayland-server.c:1740-1744 @WL].
- Doc comment of `wl_client_flush`: "Events sent to clients are queued in a buffer and written to the socket later - typically when the compositor has handled all requests and goes back to block in the event loop." [read: wayland-server.c:521-531 @WL].
- Events go through `handle_array(..., wl_closure_send)` for `wl_resource_post_event*` and `handle_array(..., wl_closure_queue)` for `wl_resource_queue_event*` [read: wayland-server.c:228-299 @WL]. No flush there; only the implicit threshold flushes inside `wl_connection_queue` / `wl_connection_put_fd`.
- New client connection: `wl_connection_create(fd, display->max_buffer_size)` [read: wayland-server.c:606 @WL]; display default `display->max_buffer_size = WL_BUFFER_DEFAULT_MAX_SIZE` [read: wayland-server.c:1333 @WL].
- `wl_display_set_default_max_buffer_size`: values below `WL_BUFFER_DEFAULT_MAX_SIZE` are raised to it; doc: "The minimum buffer size is 4096."; applies to new clients only [read: wayland-server.c:1803-1832 @WL].
- `wl_client_set_max_buffer_size`: same clamp to 4096 minimum [read: wayland-server.c:2583-2609 @WL].

Client ([src/wayland-client.c @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/src/wayland-client.c))
- Requests: `wl_closure_send(closure, proxy->display->connection)` under the display mutex, no flush [read: wayland-client.c:949 @WL].
- `wl_display_flush` calls `wl_connection_flush`; never blocks; EAGAIN/EPIPE not fatal [read: wayland-client.c:2446-2469 @WL]. Doc: "Clients should always call this function before blocking on input from the display fd." [read: wayland-client.c:2434-2435 @WL].
- `wl_display_dispatch_queue_timeout` flushes (`wl_display_flush`, polling POLLOUT on EAGAIN) before reading [read: wayland-client.c:2103-2123 @WL].
- Client connection is created unbounded: `wl_connection_create(display->fd, 0)` [read: wayland-client.c:1307 @WL]; "Client buffers are unbounded by default." [read: wayland-client.c:2476 @WL].
- `wl_display_set_max_buffer_size` passes the value straight to `wl_connection_set_max_buffer_size`; 0 = unbounded [read: wayland-client.c:2471-2495 @WL].

Buffer-size mechanics (connection.c)
- `get_max_size_bits_for_size` starts at `WL_BUFFER_DEFAULT_SIZE_POT` (12) and only grows; so any non-zero max is >= 4096; 0 means unbounded [read: connection.c:196-209 @WL]. `ring_buffer_get_bits_for_size` also never goes below 12 bits [read: connection.c:230-242 @WL].
- The max size is applied to all four ring buffers, including `fds_in`/`fds_out` [read: connection.c:298-317 @WL].
- The max buffer size is a capacity limit (`ring_buffer_ensure_space` fails with E2BIG, connection.c:253-279), not a flush trigger; the flush trigger stays at the constant 4096 bytes [read: connection.c:593 @WL].

Environment variables / build options
- `getenv` calls in `src/`: `WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR`, `WAYLAND_SOCKET`, `WAYLAND_DEBUG`, `NO_COLOR`, `FORCE_COLOR` [read: rg `getenv` over src/ @WL: wayland-client.c:1164,1170,1242-1244,1357; wayland-server.c:1281-1283,1911,2150; connection.c:1569]. None touches buffering or flushing.
- `meson_options.txt` options: `libraries`, `scanner`, `tests`, `documentation`, `docbook_validation`, `dtd_validation`, `icon_directory` [read: meson_options.txt:1-25 @WL]. None touches buffering. `MAX_FDS_OUT` and `WL_BUFFER_DEFAULT_SIZE_POT` are plain `#define`s without `#ifdef` override [read: connection.c:66, wayland-private.h:50 @WL].

### Inferences
- [inferred] One sendmsg per message happens only if the sending APPLICATION calls `wl_display_flush` (client) or `wl_client_flush` / `wl_display_flush_clients` (server) after every single message and each flush completes. Nothing outside the sending process can switch this on in libwayland 1.26.0.
- [inferred] Even an application that flushes after every message does not give a guaranteed 1:1 mapping: a flush that hits EAGAIN leaves bytes queued, and later messages' fds then ride with the leftover bytes (cases 1 and 3 above).
- [inferred] Raising the buffer size (Mutter: 1 MiB) changes how much can pile up while the socket is blocked, not the grouping of a normal flush.
- [inferred] A server using `wl_resource_queue_event` only: `want_flush` stays 0 and `wl_connection_flush` is a no-op until a `post_event` or a threshold sets it.

### Gaps
- Did not search wayland-devel / GitLab issues or MRs for proposals of per-message flushing or fd framing; no statement about upstream plans.
- Did not read `src/event-loop.c` beyond confirming by rg that it contains no `wl_connection_flush`, `wl_closure_send` or `wl_closure_queue` call; its idle/post-dispatch sources were not examined.

## Incoming side of libwayland: how the receiver takes fds

### Takeaway
The receiver appends every received fd to one FIFO (`fds_in`) regardless of which bytes it came with, and pops one fd each time demarshalling reaches an `fd` argument. Early fds are fine; a missing fd at demarshal time is an immediate error (no waiting), which kills the connection.

### Cited Findings
- `wl_connection_read` loops `recvmsg(MSG_DONTWAIT | MSG_CMSG_CLOEXEC)` into the `in` ring buffer with a control buffer of `CLEN` (room for 28 fds), until EAGAIN/EOF or the buffer max is reached; after each call `decode_cmsg(&connection->fds_in, &msg)` [read: connection.c:517-567 @WL; cloexec in src/wayland-os.c:179-198 @WL].
- `decode_cmsg` appends the payload of every `SOL_SOCKET`/`SCM_RIGHTS` cmsg to `fds_in`; if `fds_in` cannot grow it closes the fds and returns -1 with `EOVERFLOW` [read: connection.c:413-444 @WL].
- `wl_connection_read` does not inspect `msg.msg_flags` (no `MSG_CTRUNC` check) [read: connection.c:537-565 @WL].
- Server dispatch loop: reads the 8-byte header, `if (len < size) break;` — waits only for BYTES of a whole message, then looks up the object and signature and calls `wl_connection_demarshal` [read: wayland-server.c:411-477 @WL]. Client equivalent: `if (len < size) return 0;` then `wl_connection_demarshal` [read: wayland-client.c:1608-1652 @WL].
- Demarshal of an fd argument: `if (connection->fds_in.tail == connection->fds_in.head) { wl_log("file descriptor expected, object (%d), message %s(%s)\n", ...); errno = EINVAL; goto err; }`, else copy one int from `fds_in` and advance the tail [read: connection.c:1055-1068 @WL].
- Consequence on the server: `closure == NULL` -> `wl_resource_post_error(client->display_resource, WL_DISPLAY_ERROR_INVALID_METHOD, "invalid arguments for %s#%u.%s", ...)` and the client is destroyed via `client->error` [read: wayland-server.c:479-516 @WL]. On the client: `queue_event` returns -1 [read: wayland-client.c:1651-1654 @WL], and `read_events` then calls `display_fatal_error(display, errno)` [read: wayland-client.c:1770-1774 @WL].
- Client, event for a destroyed (zombie) proxy: closes `zombie->fd_count[opcode]` fds from `fds_in` and consumes the bytes [read: wayland-client.c:1611-1642 @WL]. For an unknown id (no zombie) it closes 0 fds.
- Messages larger than 4096 bytes are rejected on both sides [read: wayland-server.c:430-436, wayland-client.c:1601-1606 @WL].

### Inferences
- [inferred] For a libwayland receiver, an fd must be in `fds_in` by the time the last byte of its message has been read into `in` AND dispatch runs. Because `wl_connection_read` drains the socket until EAGAIN before dispatch, "same or earlier sendmsg" is always safe; "a later sendmsg" is only safe if it happens to be in the socket already. A proxy must therefore never forward an fd after the last byte of its message.
- [inferred] A proxy that forwards fds too EARLY is harmless for libwayland receivers, as long as ORDER is kept: the FIFO does not care which bytes an fd came with.
- [inferred] A proxy that drops message bytes but forwards the message's fds shifts every later fd by one position (FIFO desync) — the receiver hands the wrong fd to the next fd-taking message and reports no error until the queue runs dry or fds leak. Likewise dropping an fd without its message.
- [inferred] A receiver reading with a control buffer for 28 fds matches the sender's max of 28 fds per sendmsg; a proxy sending more than 28 fds in one `sendmsg` risks truncation at a libwayland receiver ([from memory]: the kernel discards fds that do not fit and sets `MSG_CTRUNC`; libwayland does not check the flag, see above).

### Gaps
- Kernel truncation semantics not read (see previous Gaps).

## Mutter 51.0: where and when it flushes clients

### Takeaway
Mutter flushes all clients in exactly one place: the `prepare` function of its GLib "Wayland events" source, i.e. once per main-loop iteration before polling. So everything Mutter sent to a client during one main-loop iteration leaves in one flush (subject to the 4096-byte / 28-fd thresholds). Mutter raises the default max buffer size to 1 MiB.

### Cited Findings
- `wayland_event_source_prepare()` calls `wl_display_flush_clients (source->display)` and returns FALSE with timeout -1 [read: src/wayland/meta-wayland.c:128-139 @MU].
- `wayland_event_source_dispatch()` calls `wl_event_loop_dispatch (loop, 0)` [read: src/wayland/meta-wayland.c:141-152 @MU]; the source watches `wl_event_loop_get_fd (loop)` with `G_IO_IN | G_IO_ERR` [read: meta-wayland.c:174-176 @MU].
- `wl_display_set_default_max_buffer_size (compositor->wayland_display, 1024 * 1024);` [read: src/wayland/meta-wayland.c:957-958 @MU].
- `rg "wl_display_flush_clients|wl_client_flush|max_buffer_size|wl_event_loop_dispatch|wl_event_loop_get_fd"` over the whole mutter-51.0 tree hits only `src/wayland/meta-wayland.c` (lines 136, 149, 175, 957) [read: rg output @MU]. No `wl_client_flush` anywhere in Mutter 51.0.
- Mutter requires `wayland-server >= 1.26` [read: meson.build:49 @MU].
- Writable-socket retry after EAGAIN happens inside libwayland (`wl_client_connection_data`, `WL_EVENT_WRITABLE`) [read: wayland-server.c:389-398 @WL], reached through Mutter's `wl_event_loop_dispatch`.

### Inferences
- [inferred] Events Mutter emits to one client within one main-loop iteration (e.g. `wl_data_device.data_offer` + `wl_data_offer.offer` x n + `selection`, or several `wl_keyboard.keymap` / `wl_data_source.send` with fds) are batched into one sendmsg with all their fds in one cmsg.
- [inferred] GLib calls `prepare` of every source before each poll, so the flush cadence is "every main-loop iteration", not tied to frame timing. (GSource semantics [from memory].)
- [inferred] Nothing a client or a proxy sends changes this cadence.

### Gaps
- Whether Mutter uses `wl_resource_post_event` or `wl_resource_queue_event` for particular events was not checked (generated `*_send_*` wrappers [from memory] use post_event).
- GNOME Shell (gjs) code was not examined; it cannot call libwayland-server flush functions except through Mutter [inferred, not verified].

## Chromium: bundled or system libwayland, and where it flushes

### Takeaway
Chromium builds its own libwayland from `third_party/wayland` by default (`use_system_libwayland = false`), currently pinned to the very commit of upstream 1.26.0; the installed Google Chrome 159 binary has no `libwayland` in its dynamic dependencies and contains libwayland's log string, so it uses a statically bundled copy. Chromium flushes with plain `wl_display_flush` after request groups and before each read; it does not flush per message and never changes the buffer size.

### Cited Findings
- `declare_args() { use_system_libwayland = false }` with comment "Controls whether the build should use the version of Wayland library shipped with the system or Chromium third_party." [read: third_party/wayland/features.gni:5-9 @CR, via [gitiles](https://chromium.googlesource.com/chromium/src/+/a7d5e5cbac5358345f601c2d01cf3b78e7ef9096/third_party/wayland/features.gni)].
- `third_party/wayland/BUILD.gn`: under `if (!use_system_libwayland)` it compiles `src/src/connection.c`, `wayland-os.c` (`source_set("wayland_private")`, :115-119), `wayland-client.c` (:201-202, :227-228), `wayland-server.c` etc.; the else branch (:298 onward) uses `pkg_config` [read: BUILD.gn lines as given @CR, via [gitiles](https://chromium.googlesource.com/chromium/src/+/a7d5e5cbac5358345f601c2d01cf3b78e7ef9096/third_party/wayland/BUILD.gn); only matching lines were read, not the whole file].
- DEPS pins `src/third_party/wayland/src` to `.../wayland/wayland.git@87cc8a8728a923fc57938faa81ba0e74f34ecdc7` [read: DEPS:3283-3284 @CR] — identical to the commit of tag 1.26.0 read above.
- Installed binary: `/opt/google/chrome/chrome` (package `google-chrome-stable 159.0.8154.58-1`): `objdump -p` shows no `NEEDED` entry matching "wayland"; the binary contains the string "file descriptor expected, " (libwayland connection.c:1057) [read: local commands, 2026-12-09].
- `WaylandConnection::Flush() { wl_display_flush(display()); }` [read: ui/ozone/platform/wayland/host/wayland_connection.cc:376-378 @CR]. It is the only `wl_display_flush` call under `ui/`, `content/`, `services/` of the sparse clone outside tests [read: rg @CR]; plus `WaylandEventWatcher::Flush()` -> `wl_display_flush(display_)` [read: ui/events/platform/wayland/wayland_event_watcher.cc:229-231 @CR via [gitiles](https://chromium.googlesource.com/chromium/src/+/a7d5e5cbac5358345f601c2d01cf3b78e7ef9096/ui/events/platform/wayland/wayland_event_watcher.cc)].
- `WaylandEventWatcher::WlDisplayPrepareToRead()` calls `wl_display_prepare_read_queue` and then `Flush()` [read: wayland_event_watcher.cc:234-249 @CR, gitiles; only matched lines read]. Roundtrips use `wl_display_roundtrip_queue` [read: wayland_event_watcher.cc:199 @CR].
- Explicit `Flush()` calls after request groups exist in ~30 non-test files under `ui/ozone/platform/wayland/host` (rg count list), e.g.:
  - `DataSource<wl_data_source>::Offer`: loop of `wl_data_source_offer(...)` for all mime types, then ONE `connection_->Flush()` [read: wayland_data_source.cc:143-149 @CR].
  - `WaylandDataDeviceBase::ReadSelectionData` / `RequestSelectionData`: `data_offer_->Receive(mime_type)` (the fd-carrying `receive` request), then `connection_->Flush()`, then `RoundTripQueue()` in the sync variant [read: wayland_data_device_base.cc:42-65, 68-82 @CR].
  - `OnPing`: `xdg_wm_base_pong` then `Flush()` [read: wayland_connection.cc:619-625 @CR].
- No `wl_display_set_max_buffer_size` call in `ui/`, `content/`, `services/` of the sparse clone [read: rg @CR].

### Inferences
- [inferred] Chrome's sender behaviour is exactly the libwayland `connection.c` behaviour described above (same commit at Chromium HEAD); a system-library update or an `LD_PRELOAD` of libwayland does not affect Google Chrome because the code is linked in.
- [inferred] A clipboard read (`wl_data_offer.receive` + fd) is followed directly by a flush, so that request normally leaves in a sendmsg whose cmsg holds just that one fd — unless earlier unflushed requests with fds are still queued (then they share the sendmsg), or a previous flush hit EAGAIN.
- [inferred] Requests issued from other code paths between two flushes (e.g. buffer attach/commit with dmabuf or shm fds via `zwp_linux_buffer_params_v1.add` / `wl_shm.create_pool`) are batched with whatever else is queued; the proxy must expect multi-message, multi-fd sends from Chrome.

### Gaps
- The libwayland revision bundled in Chrome 159.0.8154.58 was not determined (local clone is at HEAD of 2026-12-05, not the 159 branch DEPS).
- Chrome's GPU process also talks Wayland in some configurations ([from memory]); `ui/ozone/platform/wayland/gpu` was not examined for flush behaviour.
- The whole of `wayland_event_watcher.cc` / `_glib.cc` / `_fdwatch.cc` was not read, only the lines matching `wl_display_*` and method definitions.
- A Debian `chromium` package is not installed here; whether Debian builds with `use_system_libwayland=true` was not checked.

## Does any Wayland protocol request/event let one peer influence the other's batching

### Takeaway
No such mechanism was found: the wire-format spec declares the position of ancillary data unspecified, the core protocol XML contains no request or event about flushing or batching, and libwayland's flush points depend only on local calls and local thresholds.

### Cited Findings
- `rg -i "flush|batch|ancillary" protocol/wayland.xml` returns no match [read: protocol/wayland.xml @WL] — [wayland.xml @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/protocol/wayland.xml).
- Spec: "The protocol does not specify the exact position of the ancillary data in the stream, except that the order of file descriptors is the same as the order of messages and `fd` arguments within messages on the wire." [read: doc/book/src/Protocol.md:119-121 @WL] — [Protocol.md](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/doc/book/src/Protocol.md)
- All flush triggers in libwayland are local: explicit flush calls, 4096-byte threshold, 28-fd threshold, socket-writable callback (citations in the sections above).

### Inferences
- [inferred] Indirect influence only: a peer that does not read fills the socket buffer and causes EAGAIN on the sender, which makes the grouping coarser (more accumulated), never finer. A request such as `wl_display.sync` makes the compositor queue a `done` event but does not make it flush at a message boundary.
- [inferred] For the proxy this means per-message fd attribution cannot be obtained from the sender by any in-band means; it needs either the message signatures (protocol XML) or control over the sending process's flush calls.

### Gaps
- Extension protocols (wayland-protocols, GNOME/KDE private protocols) were not searched; "no" is confirmed only for the core `wayland.xml` and the wire-format text. I know of no extension that does this [from memory].
