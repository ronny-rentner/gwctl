# Existing Wayland proxies and fd assignment for messages of unknown protocols

Claim markers: **[read: file:line @commit]** = I read that code/doc in a shallow clone under
`/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/research-src/proxies/<dir>` (2026-12-09);
**[doc: URL]** = read in documentation / issue text; **[inferred]** = my conclusion from what I read;
**[from memory]** = not verified in this session; **[search summary]** = seen only as a web-search summary, primary page not fetched.

Clones and commits used:

| dir | upstream | commit (date) |
|---|---|---|
| waypipe | https://gitlab.freedesktop.org/mstoeckl/waypipe (Rust, main) | 9ae2be4 (2026-12-08) |
| waypipe-c | same repo, tag v0.9.2 (last C-only release) | db328a8 (2024-11-18) |
| wl-mitm | https://github.com/PeterCxy/wl-mitm | fd1f9da (2026-08-16) |
| filterway | https://github.com/andrewbaxter/filterway | b6a8870 (2026-09-20) |
| wlproxy | https://github.com/powerman/wlproxy (fork of filterway, `uds = "0.4"`) | 3eff183 (2026-11-22) |
| wayland-firewall | https://github.com/wochap/wayland-firewall | bfa5f63 (2026-09-03) |
| wheelproxy | https://github.com/larsoyd/wheelproxy | 0c86cbc (2026-10-19) |
| wlhax | https://github.com/dwapp/wlhax (fork) | e747cf0 (2026-08-28) |
| wayland-proxy-virtwl | https://github.com/talex5/wayland-proxy-virtwl | 4123710 (2026-10-08) |
| wl-proxy (local) | https://github.com/mahkoh/wl-proxy, `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/wl-proxy` | upstream e5d9e59 (2026-12-01) + 1 local commit a5097ad |
| moz-wayland-proxy | https://github.com/stransky/wayland-proxy (upstream of mozilla-central `third_party/wayland-proxy`) | 14d4caa (2024-09-04) |
| wldbg | https://github.com/mchalupa/wldbg | a443a4f (2023-10-19) |
| wayland-debug | https://github.com/wmww/wayland-debug | fa01b14 (2026-10-23) |
| wprs | https://github.com/wayland-transpositor/wprs | 12b864d (2026-08-31) |
| platform2 (sommelier) | https://chromium.googlesource.com/chromiumos/platform2 `vm_tools/sommelier` | 4b562cd (2026-12-09) |
| wayland | https://gitlab.freedesktop.org/wayland/wayland | f2ecaa6 (2026-10-27) |
| wayland-protocols | https://gitlab.freedesktop.org/wayland/wayland-protocols | 309f384 (2026-11-23) |
| wl-relabel, wl-uinput-proxy | github.com/valentin-morice/wl-relabel, github.com/pgaskin/wl-uinput-proxy | 42eee20, c24cdf3 |

## 1. Per project: handling of unknown interfaces and of the fds arriving with them; forwarder vs parser

### Takeaway
No project assigns fds to messages of unknown protocols. They split into three groups: (a) full parsers that make unknown messages impossible by hiding unknown globals or killing the connection (wl-proxy, wl-mitm, sommelier, wayland-proxy-virtwl, wprs); (b) fd-order forwarders that never assign fds and only drop fd-less messages (filterway, wayland-firewall, wheelproxy, Mozilla wayland-proxy, wldbg, wlhax); (c) waypipe, which parses known protocols, forwards unknown messages "assuming no fds are attached" and blacklists globals whose fds it cannot handle. One forwarder (powerman/wlproxy) does drop messages and closes every fd accumulated so far, which is wrong for batches.

### Cited Findings

**waypipe (Rust, current)** — parser with pass-through for unknown messages
- Unknown object id or opcode out of range goes to `proc_unknown_way_msg` [read: src/tracking.rs:1546-1572 @9ae2be4]. — [waypipe](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/9ae2be4/src/tracking.rs#L1546)
- In the direction Wayland socket -> channel, the unknown message is copied with the comment "Copy message to channel, assuming no fds are attached"; no fd is taken from the queue [read: src/tracking.rs:1169-1176 @9ae2be4]. — [waypipe](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/9ae2be4/src/tracking.rs#L1169)
- Between the two waypipe instances the wire format IS self-describing for fds: waypipe tags each message with its fd count in bits 11-15 of the opcode half of header word 2 (`copy_msg_tag_fd`, "tag message as using one file descriptor"; opcode read as `header2 & ((1<<11)-1)`, "drop bits 11-16 from the opcode, as these may encode fds") [read: src/tracking.rs:1058-1077, 1538-1539 @9ae2be4]. The receiving instance, for an unknown message, reads `ntagfds` from that tag, logs "Unidentified message has {} fds attached according to other Waypipe instance; blindly transferring them" and moves that many fds [read: src/tracking.rs:1123-1168 @9ae2be4]. Since the sending side never tags unknown messages, the tag is only non-zero there if the two instances know different protocol sets [inferred]. — [waypipe](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/9ae2be4/src/tracking.rs#L1117)
- Comment in that function: "This is usually safe for simple file transfers (like keymaps), where as long as the sending side recognizes the file it can be replicated OK. But without protocol references, a continuously updated file descriptor (pipe, shm or dma buffer) will be dropped and later updates to it will fail." [read: src/tracking.rs:1126-1130 @9ae2be4]
- Only recognised interface names are tracked on `wl_registry.bind`: "Only track recognized object types; messages for unrecognized types will be ignored." [read: src/tracking.rs:1025-1026 @9ae2be4]
- Globals hidden from the client (`wl_registry.global` dropped): `wl_drm`, `wp_drm_lease_device_v1`, `zwlr_export_dmabuf_manager_v1`, `zwp_linux_explicit_synchronization_v1`, `wp_security_context_manager_v1` ("sends socket listen fd over network"); versions of `wl_shm`, `zwp_linux_dmabuf_v1`, `wp_linux_drm_syncobj_manager_v1`, `ext_image_copy_capture_manager_v1` are capped to the compiled-in version "because future versions are very likely to require additional handling" [read: src/tracking.rs:4238-4262 @9ae2be4].
- Man page: "It does not filter which Wayland protocols the compositor makes available to the client (with a few exceptions for protocols that require file descriptors which Waypipe cannot yet handle)." [read: waypipe.scd:310-313 @9ae2be4] — [waypipe.scd](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/9ae2be4/waypipe.scd#L310)
- The Rust sources contain no fstat-based fd classification in the message path (`rg fstat|S_IFMT|F_GET_SEALS` hits only a comment in util.rs:658 and a fuzzing helper in kernel.rs:70) [read: @9ae2be4].

**waypipe (C, v0.9.2)** — same model, plus fstat typing of leftover fds
- `handle_message` returns `PARSE_UNKNOWN` for an unidentified object or opcode before any fd is consumed [read: src/parsing.c:361-391 @db328a8]; the message bytes are still copied [read: src/parsing.c:548-565 @db328a8]. — [parsing.c](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/v0.9.2/src/parsing.c#L361)
- Same fd-count tag between instances: "Messages sent over the wire are tagged with the number of file descriptors that are bound to the message. This incidentally limits the number of fds to 31, and number of messages per type 2047." [read: src/parsing.c:368-384 @db328a8]
- If anything in a batch was unknown, all shadow fds without an owner are marked dirty ("All-un-owned buffers are assumed to have changed.") [read: src/parsing.c:568-581 @db328a8].
- fd TYPE detection: `get_fd_type()` uses only `fstat`: `S_ISREG` -> FDC_FILE (+ size), `S_ISFIFO|S_ISCHR|S_ISSOCK` -> FDC_PIPE (with an error log for chr/sock: "Proceeding under the assumption that it is pipe-like"), else FDC_UNKNOWN with "Note: we cannot at the moment reliably identify a dmabuf; trying to do so by importing it may file if we have the wrong parameters." and "expect an application crash!" [read: src/shadow.c:351-395 @db328a8]. — [shadow.c](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/v0.9.2/src/shadow.c#L351)
- fstat is used for two things: (1) `translate_fds` "Autodetect type + create shadow fd" for an fd that has no shadow yet when it is shipped [read: src/mainloop.c:140-158 @db328a8]; (2) sanity checks inside handlers of KNOWN messages, e.g. the fd of `wl_keyboard.keymap`/`wl_shm.create_pool` must be FDC_FILE with matching size [read: src/handlers.c:962-974, 997-1015, 1678-1688, 1975-1988 @db328a8]. It is never used to decide which message an fd belongs to [read: all `get_fd_type` call sites, `rg get_fd_type src/` @db328a8].
- Hidden globals: `zwp_linux_explicit_synchronization_v1`, `wp_linux_drm_syncobj_manager_v1`, `wp_security_context_manager_v1`, `wp_drm_lease_device_v1` ("requires novel fd translation, not yet supported"); dmabuf globals dropped without a render node [read: src/handlers.c:395-447 @db328a8].

**wl-mitm** — full parser, unknown = connection terminated
- The decoder hands each framed message ALL fds seen so far; comment: "fds aren't guaranteed to be separated between messages; therefore, there is no way for us to tell that all fds here belong to the current message without actually loading the Wayland XML protocols. Instead, downstream parsers should return any unused fds back to the decoder" [read: src/codec.rs:17-24 @fd1f9da]. `return_unused_fds` pushes the unconsumed ones back to the front of the queue [read: src/codec.rs:116-125 @fd1f9da]; the count comes from generated `num_consumed_fds()` per message type [read: protogen/src/types.rs:118, 207-208; src/proto.rs:49-51 @fd1f9da]. — [codec.rs](https://github.com/PeterCxy/wl-mitm/blob/fd1f9da/src/codec.rs#L17)
- Unknown object or (interface, opcode) -> `WaylandProtocolParsingOutcome::Unknown` [read: src/proto.rs:234-244, 254-264 @fd1f9da] -> log "Malformed or unknown request"/"event" and `outcome.terminate()` [read: src/state.rs:222-239, 444-446 @fd1f9da].
- README: globals not in `allowed_globals` are blocked; "any message that creates a new object ID ... will result in undefined behavior if filtered"; "The most reliable (and the only protocol-compliant) way to prevent a client from using certain features is to block the entire global object"; protocol coverage "achieved by pulling in all XMLs from the wayland-explorer project" [read: README.md:58-76, 95-99 @fd1f9da]. — [README](https://github.com/PeterCxy/wl-mitm/blob/fd1f9da/README.md)

**mahkoh/wl-proxy** — full parser (generated for every protocol), unknown globals silently hidden
- `wl_registry.global` handler: `let Some(arg1) = ObjectInterface::from_str(arg1) else { return Ok(()); }` and `if max_version == 0 { return Ok(()); }` against the configured `Baseline`; version capped with `max_version.min(arg2)` [read: wl-proxy/src/protocols/wayland/wl_registry.rs:569-576 @e5d9e59]. — [wl-proxy](https://github.com/mahkoh/wl-proxy)
- Baseline doc: "This type determines the upper bound for the globals and global versions advertised by a State. Baselines allow new protocols and new protocol versions to be added to this crate without changing the behavior of applications using the crate." [read: wl-proxy/src/baseline.rs:13-17 @e5d9e59]
- A message on an object with unknown interface is an error (`MessageError` "message {} on object {} with unknown interface"; `ObjectErrorKind::UnknownMessageId`, `UnsupportedInterface`) [read: wl-proxy/src/endpoint.rs:80-84; wl-proxy/src/object.rs:610-623 @e5d9e59].
- Outgoing side keeps per-message fd framing: `MessageFormatter::drop` records `FdOffset { offset_bytes, num_fds }` per message, and the flush cuts the `sendmsg` at the next fd offset so each message's fds go out with that message's first byte [read: wl-proxy/src/trans.rs:292-304, 195-236 @e5d9e59].
- wl-relabel and wl-uinput-proxy are built on this crate (`wl-proxy = { ..., features = ["all-protocols"] }`) [read: Cargo.toml @42eee20 / @c24cdf3].

**sommelier (ChromiumOS)** — nested compositor on libwayland-server + libwayland-client, whitelist of globals
- `sl_registry_handler` is an `if/else if` chain over fixed interface names (`wl_compositor`, `wl_subcompositor`, `wl_shm`, `wl_shell`, `wl_output`, `wl_seat`, `zwp_relative_pointer_manager_v1`, `zwp_pointer_constraints_v1`, `wl_data_device_manager`, `xdg_wm_base`, `zaura_shell`, `wp_viewporter`, `zwp_linux_dmabuf_v1`, `zwp_linux_explicit_synchronization_v1`, `zcr_keyboard_extension_v1`, `zwp_text_input_manager_v1`, `zcr_text_input_extension_v1`, `zcr_gaming_input_v2`, `zcr_stylus_v2`, `zxdg_output_manager_v1`, `wp_fractional_scale_manager_v1`, `zwp_idle_inhibit_manager_v1`) with no final `else`: any other global is ignored and never re-exported [read: vm_tools/sommelier/sommelier.cc:508-803 @4b562cd]. — [sommelier.cc](https://chromium.googlesource.com/chromiumos/platform2/+/4b562cd/vm_tools/sommelier/sommelier.cc)
- It connects upstream with `wl_display_connect(_to_fd)` and serves the client with `wl_client_create` [read: sommelier.cc:4544-4586 @4b562cd]; all fd assignment is done by libwayland from the compiled-in interface descriptions [inferred].

**wayland-proxy-virtwl** — full parser (ocaml-wayland), whitelist of globals
- README: "The proxy can only relay messages it knows about."; adding a protocol requires extending `relay.ml`'s registry list and `on_bind` [read: README.md:240-256 @4123710]. — [README](https://github.com/talex5/wayland-proxy-virtwl/blob/4123710/README.md)
- `make_registry` builds the client-visible registry from a fixed module list, skipping what the host lacks ("Host doesn't support service %s, so skipping") [read: src/relay.ml:1371-1380 @4123710].

**wprs** — not a proxy at wire level
- `wprsd` "implements a wayland compositor using Smithay", `wprsc` is a Smithay Client Toolkit client, between them "a custom protocol"; "Currently only the the Core and XDG shell protocols are implemented." [read: README.md:128, 139-180 @12b864d]. — [README](https://github.com/wayland-transpositor/wprs/blob/12b864d/README.md)

**filterway** — fd-order forwarder, parses only a handful of messages
- Reads one message at a time (header, then body); every `recv` adds its SCM_RIGHTS fds to `ancillary_accum` [read: src/main.rs:164-185, 308-316; src/proto.rs:40-47 @b6a8870]. The message is then written together with ALL fds accumulated so far and the list is cleared [read: src/main.rs:571-580, 690-702 @b6a8870]. Fds are therefore forwarded in order, attached to whichever message was being read when they arrived; no count is known or needed [inferred from that code]. — [main.rs](https://github.com/andrewbaxter/filterway/blob/b6a8870/src/main.rs#L571)
- It tracks only display, registry, xdg_wm_base/xdg_toplevel and zwlr_layer_shell objects; everything else passes unmodified. The only dropped message is the `wl_registry.global` event for `zwlr_layer_shell_v1` under `--reject-layer-shell` ("Hide the layer shell global from the client, and disconnect any client that binds it anyway") [read: src/main.rs:78-79, 364-368, 675-680 @b6a8870].

**powerman/wlproxy (the Rust proxy using `uds`)** — fork of filterway that drops messages and closes all accumulated fds
- FD passing via `uds` `UnixStreamExt::send_fds/recv_fds` [read: AGENTS.md:71-72; vibecode/src/lib.rs:160-195 @3eff183].
- `--block <interface>`: the `global` event is dropped; a `bind` to a blocked interface is dropped and the new id is put into `blocked_objects`; every later request on a blocked object id is dropped [read: vibecode/src/lib.rs:218-262, 459-466 @3eff183].
- On every drop it calls `drop_fds(&mut ancillary_accum)`, i.e. closes every fd received up to that message [read: vibecode/src/lib.rs:154-158, 389-392, 464-465 @3eff183]. — [lib.rs](https://github.com/powerman/wlproxy/blob/3eff183/vibecode/src/lib.rs#L389)
- libwayland sends up to 28 queued fds with the first `sendmsg` of a flush, ahead of the bytes of the messages they belong to (see section 2), so this accumulated list can contain fds of later messages in the same batch [inferred]. Closing them desynchronises the stream. This is the naive "all fds seen so far belong to this message" heuristic, and it is unreliable.

**wayland-firewall** — raw forwarder that documents the "only drop fd-less messages" rule
- Spec: "The proxy SHALL forward file descriptors passed via SCM_RIGHTS ancillary data" and forwards "messages as raw bytes without parsing protocol content" outside registry traffic [read: openspec/specs/proxy-core/spec.md:36-48 @bfa5f63].
- Spec requirement "File descriptor safety for filtered messages": "WHEN the proxy filters a `wl_registry.global`, `global_remove`, or `bind` message THEN no file descriptors SHALL be affected, as these message types carry zero fds by protocol definition"; "WHEN a recvmsg batch contains both filtered registry messages and forwarded messages with fds THEN the proxy SHALL forward all fds (they belong to the forwarded messages) and drop only the registry message bytes" [read: openspec/specs/protocol-filtering/spec.md:80-89 @bfa5f63]. README: "Filtered message types (global, global_remove, bind) carry zero fds by protocol definition" [read: README.md:70 @bfa5f63]. — [spec](https://github.com/wochap/wayland-firewall/blob/bfa5f63/openspec/specs/protocol-filtering/spec.md)
- Code: `pending_fds.extend(batch.fds)`; all pending fds are sent with the first chunk of the next output [read: src/proxy.rs:181-201, 246-249, 266-285 @bfa5f63].

**wheelproxy** — raw forwarder for Chromium, rewrites pointer events only
- README: "forwards both directions byte for byte, file descriptors included" [read: README.md:44 @0c86cbc]. `flush()` sends up to 28 queued fds per `sendmsg` and holds one data byte back per further fd batch "so no fds are stranded once the data drains" [read: wheelproxy.c:373-402 @0c86cbc]. — [wheelproxy.c](https://github.com/larsoyd/wheelproxy/blob/0c86cbc/wheelproxy.c#L373)

**Mozilla wayland-proxy (stransky/wayland-proxy, vendored as mozilla-central `third_party/wayland-proxy`)** — pure byte + fd forwarder, no parsing
- README: "Wayland proxy is load balancer between Wayland compositor and Wayland client." [read: README.md:3 @14d4caa]. A `WaylandMessage` is one `recvmsg` result (bytes + up to `MAX_LIBWAY_FDS` 28 fds) and is written with one `sendmsg` carrying the same fds [read: src/wayland-proxy.cpp:32-33, 150-201, 207-246 @14d4caa]. No opcode, object or registry handling exists in the sources (`rg -i "opcode|parse|wl_registry"` finds nothing) [read: @14d4caa]. — [wayland-proxy.cpp](https://github.com/stransky/wayland-proxy/blob/14d4caa/src/wayland-proxy.cpp)

**wldbg** — forwarder with decoding for display only
- For each chunk it calls a private-libwayland helper `wl_connection_copy_fds(wl_connection, write_wl_conn)`, which moves the whole `fds_in` ring of the source connection into `fds_out` of the destination, independent of message boundaries [read: src/wldbg.c:362; wayland/connection.c:413-435 @a443a4f]. Unknown interfaces are printed as "unknown" [read: src/resolve.c:50-51; src/print.c:676 @a443a4f]. — [wldbg.c](https://github.com/mchalupa/wldbg/blob/a443a4f/src/wldbg.c#L362)

**wlhax** — forwarder with decoding for display only
- Each packet carries the fds parsed from the `recvmsg` that read it and is re-sent with them; unknown objects are labelled "(unknown)" [read: protocol.go:43-78, 104-105; proxy.go:350-367 @e747cf0].

**wayland-debug** — not a proxy
- Run mode "will run the program with `WAYLAND_DEBUG=1` and parse the resulting protocol messages"; GDB mode runs as a GDB plugin [read: readme.md:19-23 @fa01b14]. It never touches the socket. — [readme](https://github.com/wmww/wayland-debug/blob/fa01b14/readme.md)

**Qubes OS** — compositor, not a proxy
- DemiMarie/qubes-wayland "is a GUI agent for Qubes OS that supports the Wayland display server protocol"; the build needs `wayland-server` and wlroots-style dependencies [doc: https://github.com/DemiMarie/qubes-wayland README]. Search summary of the repo: "The compositor uses wlroots for all Wayland-related functionality". — [qubes-wayland](https://github.com/DemiMarie/qubes-wayland)

**Spectrum OS proposal (2021)**
- Alyssa Ross proposed a proxy that "would decode and re-encode every Wayland request" and "would discard any request it didn't understand"; Jean-Philippe Ouellet replied (2021-05-22) that proxy and compositor could desynchronise at the parsing layer, "possibly leading to different interpretations of framing boundaries", and suggested hardened parser libraries inside compositors instead. Fds are not discussed there. — [spectrum-discuss](https://inbox.spectrum-os.org/spectrum-discuss/CABQWM_BsEesd2pdEPEJpLicrzozN3-s1Wm1d+FKOmX222r=GwQ@mail.gmail.com) (read through a fetch summary, not the raw mail)

**Flatpak / security-context**
- `wp_security_context_manager_v1.create_listener(listen_fd, close_fd)` moves the filtering into the compositor: "The compositor will accept new client connections on listen_fd" [read: wayland-protocols staging/security-context/security-context-v1.xml:64-82 @309f384]. This design needs no proxy, so no fd assignment arises [inferred]. — [security-context-v1.xml](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/blob/309f384/staging/security-context/security-context-v1.xml)

### Inferences
- Classification. Parsers that assign fds from protocol definitions: wl-proxy, wl-mitm, sommelier, wayland-proxy-virtwl, wprs, waypipe (known protocols only). Forwarders that never assign fds: Mozilla wayland-proxy, wheelproxy, wayland-firewall, filterway, wlhax, wldbg. Wrong assigner: powerman/wlproxy.
- Every parser removes unknown messages from existence instead of handling them: unknown global hidden (wl-proxy, sommelier, virtwl, waypipe for fd-critical ones) or connection killed (wl-mitm). Hiding the global is sufficient because a client cannot create objects of an interface whose global it never saw, and extension objects are only reachable through their global.
- Every forwarder that drops anything drops only messages that carry no fds by definition (registry `global`, `global_remove`, `bind`), except powerman/wlproxy.
- waypipe's pass-through of unknown messages has the exact failure the question describes: an fd of an unknown message stays in the queue and is consumed by the next known fd-carrying message. Its mitigation is the blacklist of fd-carrying globals it cannot translate, not a detection mechanism.

### Gaps
- mozilla-central's vendored copy was not diffed against stransky/wayland-proxy 14d4caa; the vendored file may be newer.
- sommelier-rs (https://github.com/google/sommelier-rs, "state-tracking Wayland proxy" per search summary) not read.
- No dedicated Qubes "Wayland proxy" found beyond the qubes-wayland compositor; no Flatpak Wayland proxy exists [from memory for the latter; not verified].
- wldbg's pass API (whether a pass can drop a message and what happens to fds) not read.

## 2. Discussions about a self-describing wire format, per-message fd framing, protocol-agnostic proxies

### Takeaway
Upstream acknowledges the defect (wayland/wayland issue #98, open since 2019, label Protocol-next) and nothing has been merged: the 2025 `wl_upgrade` draft (!492) that puts an 8-bit fd count into the header is an explicit proof of concept. The only normative text says fd order is preserved and fd position in the byte stream is undefined.

### Cited Findings
- Issue #98 "Wire format header does not describe number of file descriptors per message", opened 2019-06-25 by M. Stoeckl (waypipe author), state open, last update 2025-09-13: the header "does not provide a field for the number of file descriptors that is consumed"; "It's also an issue for anyone writing their own code to manipulate the Wayland protocol"; proposes using spare bits of header word 2 ("practically no messages use >4096 bytes, and no interfaces have >1024 methods"), "albeit not recommended". — [wayland#98](https://gitlab.freedesktop.org/wayland/wayland/-/issues/98)
- Pekka Paalanen (2019-06-25): "I'm not optimistic that we could ever change the header in the wire protocol without breaking things, because there is no way to stop supporting the old ways"; "No, I am not planning to propose a Wayland 2.0 any decade soon"; created label "Protocol-next". — [wayland#98](https://gitlab.freedesktop.org/wayland/wayland/-/issues/98)
- Demi Marie Obenour (2021-10-07): "It is actually possible to solve this problem, provided that both client and server are sufficiently careful about ancillary data. Specifically, when reading a message from a socket, a file descriptor is guaranteed by the kernel to belong to the *last* message that is contained (in whole or in part) in the buffer ready by `recvmsg`." — [wayland#98](https://gitlab.freedesktop.org/wayland/wayland/-/issues/98)
- Stoeckl (2025-09-10) on that idea: "If we update Wayland libraries to do this now, then in five to ten years enough clients/compositors should have updated libraries that it should be safe to rely on the behavior in practice"; it would also fix "file descriptor flooding ... caused by libwayland storing file descriptors to flush in a separate queue from message data and then flushing the file descriptors eagerly". Caveat (2025-09-12): platforms may differ in how ancillary data is linked to reads. — [wayland#98](https://gitlab.freedesktop.org/wayland/wayland/-/issues/98)
- mahkoh (2025-09-10) proposes a `wl_upgrade` global to negotiate a new wire format; implemented as MR !492 "Draft: Implement transparent wire format upgrade" (opened 2025-09-11, state open/draft): "the opcode field is split into an 8 bit opcode and an 8 bit number of file descriptors in the message"; server side in https://github.com/mahkoh/jay/pull/600. Responses: Derek Foreman "Why? ... we could just have a `WAYLAND2_DISPLAY` env var with a separate socket"; Paalanen prefers "investigating the separate socket approach" and a `wl_display2`; Vlad Zahorodnii asks "Is this just a proof of concept patch and you don't intend to get it merged?" — mahkoh (2025-09-18): "Yes". — [wayland!492](https://gitlab.freedesktop.org/wayland/wayland/-/merge_requests/492)
- MR !194 "doc: Clarify position of file descriptors in the stream" (merged 2021-12-13, commit 971a0a8b): "order of file descriptors is maintained; position of file descriptors is undefined". Current text: "The protocol does not specify the exact position of the ancillary data in the stream, except that the order of file descriptors is the same as the order of messages and `fd` arguments within messages on the wire. In particular, it means that any byte of the stream, even the message header, may carry the ancillary data with file descriptors. ... file descriptors may arrive earlier or later than the corresponding data bytes." [read: doc/book/src/Protocol.md:119-128 @f2ecaa6]. — [wayland!194](https://gitlab.freedesktop.org/wayland/wayland/-/merge_requests/194)
- libwayland itself is the reason position carries no information: `wl_connection_flush` attaches up to `MAX_FDS_OUT` (28) queued fds to each `sendmsg` of the whole output buffer, and when 28 fds are pending sends them with a single byte "to ensure all file descriptors are sent before the bytes are cleared out" [read: src/connection.c:66, 447-506 @f2ecaa6]; `wl_connection_put_fd` flushes when the fd ring is full, before the message that owns the new fd has been written [read: src/connection.c:624-637 @f2ecaa6]. — [connection.c](https://gitlab.freedesktop.org/wayland/wayland/-/blob/f2ecaa6/src/connection.c#L447)
- libwayland-client has the same problem internally and solves it only with protocol knowledge: for a destroyed proxy it keeps a `wl_zombie` with `fd_count[opcode]` computed from the interface signature (`message_count_fds`, `prepare_zombie`) and on an event for a gone/zombie object "just eat the event (and any FDs, if applicable)"; for an id with no zombie the count is 0 [read: src/wayland-client.c:61-63, 423-460, 1619-1626 @f2ecaa6]. — [wayland-client.c](https://gitlab.freedesktop.org/wayland/wayland/-/blob/f2ecaa6/src/wayland-client.c#L1619)
- Label Protocol-next on wayland/wayland currently holds #98, #100, #247 ("Notes for protocol-next design"), #255, #258, #259, #291 [read: GitLab API `issues?labels=Protocol-next`, 2026-12-09]. — [Protocol-next](https://gitlab.freedesktop.org/wayland/wayland/-/issues/?label_name%5B%5D=Protocol-next)
- wayland-devel, April 2011, thread "handling unknown messages (pt 2 of TODO)": Iskren Chernev proposed adding fd counts so a client could skip unknown messages; others argued to give up recovering from unknown messages or to ensure a client never receives messages of interfaces it does not know [search summary only; lists.freedesktop.org returned HTTP 403 to the fetch tool]. — [wayland-devel 2011-April/000912](https://lists.freedesktop.org/archives/wayland-devel/2011-April/000912.html), [000918](https://lists.freedesktop.org/archives/wayland-devel/2011-April/000918.html)
- wayland-protocols issue #92 "Todo article: Caveats of sending file descriptors over a security boundary" (open, 2022-05-12) exists; title only read. — [wayland-protocols#92](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/issues/92)

### Inferences
- There is no upstream mechanism today, and none scheduled, that lets a proxy learn a message's fd count without the protocol XML.
- Obenour's recvmsg-boundary idea needs cooperating senders (one `sendmsg` per fd-carrying message, fds attached to that message). Current libwayland (f2ecaa6) does not send that way, and Chrome uses libwayland-client [from memory], so the idea does not apply to an unmodified Chrome <-> Mutter connection. wl-proxy's sender already frames this way (section 1), which shows the sender side is cheap to implement.
- waypipe's inter-instance tag (bits 11-15 of the opcode word) and mahkoh's !492 (8-bit count) are the same idea; both only work between two cooperating endpoints.

### Gaps
- The 2011 wayland-devel thread could not be read directly (403). Its outcome is known only from the search summary.
- No search of the wayland-devel archive beyond that thread; other threads may exist.
- No discussion titled "protocol-agnostic proxy" found in wayland/wayland or wayland-protocols issue titles (title search for "proxy", "file descriptor", "filter", "sandbox", "wire format", "self-describing", "ancillary").

## 3. Heuristics: can fd TYPE inspection attribute fds to messages?

### Takeaway
No existing project attributes fds to messages by fd type. waypipe C uses `fstat` only to classify an fd it already has (file vs pipe-like) and states it cannot reliably identify a dmabuf; type inspection cannot give a count for an unknown message, so it can at best detect a mismatch after the fact.

### Cited Findings
- waypipe C `get_fd_type`: regular file / pipe-like / unknown via `fstat` only; "we cannot at the moment reliably identify a dmabuf" [read: waypipe-c src/shadow.c:351-395 @db328a8]. — [shadow.c](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/v0.9.2/src/shadow.c#L351)
- waypipe C uses the type as a plausibility check inside handlers of known messages (fd must be FDC_FILE and size must equal the message's size argument for keymap / create_pool) and logs an error otherwise [read: waypipe-c src/handlers.c:962-974, 997-1015, 1975-1988 @db328a8].
- waypipe Rust does not classify by fstat in the message path; the type follows from the known message [read: `rg` over src/*.rs @9ae2be4].
- waypipe's own statement about unknown messages with fds: files are "usually safe", but "a continuously updated file descriptor (pipe, shm or dma buffer) will be dropped and later updates to it will fail" [read: src/tracking.rs:1126-1130 @9ae2be4].
- Mozilla wayland-proxy calls `fcntl(F_GETFL)` only as a debug validity check before sending [read: src/wayland-proxy.cpp:229-236 @14d4caa].

### Inferences
- Expected fd types of the known fd-carrying messages overlap heavily: `wl_shm.create_pool`, `wl_keyboard.keymap`, `format_table`, `icc_file`, `set_gamma` are all memfd/regular files; `receive`/`send` of all selection protocols are pipes; `zwp_linux_buffer_params_v1.add` is a dma-buf; syncobj timelines are DRM syncobj fds; `create_listener` takes sockets. An unknown message can carry any of these types, so a type match does not prove ownership.
- What type inspection can do: verify, for a KNOWN message about to be dropped, that the fd at the computed queue position has a plausible type (and for `create_pool`/`keymap` that `st_size` matches the message's size argument, as waypipe C does). A mismatch proves the queue is desynchronised; a match proves nothing when several fds of the same type are queued.
- Stronger single-fd checks exist in principle: size equality for `create_pool(fd, size)` and `keymap(format, fd, size)`; pipe access mode via `F_GETFL` (`receive` passes a write end, `send` delivers a write end). None distinguishes two pipes of two `receive` requests in one batch, and none is used by any project I read.

### Gaps
- No project or document evaluates `readlink /proc/self/fd/N`, `F_GET_SEALS`, dma-buf detection (`/dmabuf:` link name, `DMA_BUF_IOCTL_*`) or sync_file detection for this purpose; reliability of these on current kernels was not tested here.

## 4. How many requests and events carry fd arguments

### Takeaway
Fd-carrying messages are rare: in core Wayland 2 of 72 requests and 2 of 62 events; in all of wayland-protocols 7 distinct requests and 7 distinct events out of 526 requests / 381 events (counts include stable+unstable duplicates); the wider wayland.app set adds 9 requests and 6 events. All but one carry exactly one fd.

### Cited Findings
Counted by parsing every `<request>`/`<event>` for `<arg type="fd">` [read: script over the XML files, 2026-12-09].

Core `wayland.xml` @f2ecaa6 — [wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/blob/f2ecaa6/protocol/wayland.xml)
- client -> compositor (requests): `wl_shm.create_pool`, `wl_data_offer.receive`
- compositor -> client (events): `wl_keyboard.keymap`, `wl_data_source.send`

wayland-protocols @309f384 (67 XML files) — [wayland-protocols](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/tree/309f384)
- requests: `zwp_linux_buffer_params_v1.add` (stable and unstable copy), `wp_linux_drm_syncobj_manager_v1.import_timeline`, `zwp_linux_surface_synchronization_v1.set_acquire_fence`, `wp_security_context_manager_v1.create_listener` (2 fds: listen_fd, close_fd), `zwp_primary_selection_offer_v1.receive`, `ext_data_control_offer_v1.receive`, `wp_image_description_creator_icc_v1.set_icc_file`
- events: `zwp_linux_dmabuf_feedback_v1.format_table` (stable and unstable copy), `zwp_linux_buffer_release_v1.fenced_release`, `zwp_primary_selection_source_v1.send`, `ext_data_control_source_v1.send`, `wp_drm_lease_device_v1.drm_fd`, `wp_drm_lease_v1.lease_fd`, `wp_image_description_info_v1.icc_file`

Additional protocols in wl-mitm's `proto/` (121 XML files taken from wayland.app; 765 requests / 415 events not already counted above) @fd1f9da — [wl-mitm proto](https://github.com/PeterCxy/wl-mitm/tree/fd1f9da/proto)
- requests: `wl_drm.create_prime_buffer`, `wl_eglstream_display.create_stream`, `zwlr_data_control_offer_v1.receive`, `zwlr_gamma_control_v1.set_gamma`, `zwp_virtual_keyboard_v1.keymap`, `zcr_color_manager_v1.create_color_space_from_icc`, `org_kde_plasma_window.get_icon`, `weston_debug_v1.subscribe`, `treeland_personalization_wallpaper_context_v1.set_fd`
- events: `zwlr_data_control_source_v1.send`, `zwlr_export_dmabuf_frame_v1.object`, `zwp_input_method_keyboard_grab_v2.keymap`, `zcr_color_space_v1.icc_file`, `tizen_embedded_compositor.socket`, `treeland_capture_session_v1.object`

### Inferences
- For Chrome on Mutter, the client -> compositor fd requests that can occur are a subset of: `wl_shm.create_pool`, `wl_data_offer.receive`, `zwp_primary_selection_offer_v1.receive` (or the `gtk_primary_selection` equivalent), `zwp_linux_buffer_params_v1.add`, `wp_linux_drm_syncobj_manager_v1.import_timeline`, color-management `set_icc_file`. Which of these globals Mutter 51 advertises and Chrome binds was not checked here.
- A proxy that carries a table of only these few (interface, opcode, fd count) entries plus the object-id -> interface tracking needed to recognise them knows the fd count of every message of every published protocol; what remains unknown are private or future protocols.

### Gaps
- `gtk_primary_selection` (`receive`/`send` with fd [from memory]; XML present in waypipe/protocols but not counted), KDE protocols outside the wayland.app set, and Mutter-private protocols were not enumerated.
- Counts are per XML message definition, not weighted by how often the messages occur.

## 5. Alternative designs that avoid the problem

### Takeaway
Documented and used in practice: (1) drop only messages that carry no fds by definition and forward fds strictly in order (wayland-firewall states it as a requirement; filterway, wheelproxy, Mozilla do it implicitly); (2) hide unknown globals so no unknown message can exist (wl-proxy, sommelier, virtwl, wl-mitm; waypipe for fd-critical globals). Nobody documents "neutralise in place"; it is a sound consequence of the wire rules and has at least one candidate verified against Mutter.

### Cited Findings
- "Drop only fd-less messages, forward all fds": wayland-firewall spec, quoted in section 1 [read: openspec/specs/protocol-filtering/spec.md:80-89 @bfa5f63]. — [spec](https://github.com/wochap/wayland-firewall/blob/bfa5f63/openspec/specs/protocol-filtering/spec.md)
- "Forward fds strictly in order, never assign": filterway, wheelproxy, Mozilla wayland-proxy, wldbg, wlhax (section 1). This is legal because the protocol only fixes fd order, not position [read: wayland doc/book/src/Protocol.md:119-128 @f2ecaa6]. — [Protocol.md](https://gitlab.freedesktop.org/wayland/wayland/-/blob/f2ecaa6/doc/book/src/Protocol.md)
- "Make unknown messages impossible by filtering the registry": wl-proxy baseline, sommelier whitelist, virtwl registry list, wl-mitm `allowed_globals`; wl-mitm README calls blocking the global "the most reliable (and the only protocol-compliant) way" [read: wl-mitm README.md:72-76 @fd1f9da]. — [wl-mitm README](https://github.com/PeterCxy/wl-mitm/blob/fd1f9da/README.md)
- "Blacklist only fd-carrying globals that cannot be handled, pass every other unknown protocol": waypipe [read: src/tracking.rs:4244-4250 @9ae2be4; waypipe.scd:310-313]. — [waypipe](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/9ae2be4/src/tracking.rs#L4244)
- "Cap the version of fd-relevant globals to the compiled-in version" so new fd-carrying messages on known interfaces cannot appear: waypipe [read: src/tracking.rs:4252-4262 @9ae2be4; waypipe-c src/handlers.c:419-435 @db328a8]; wl-proxy caps every global's version by baseline [read: wl_registry.rs:572-576 @e5d9e59].
- "Self-describing framing between cooperating endpoints": waypipe's fd-count tag in the opcode word [read: src/tracking.rs:1058-1077 @9ae2be4]; wl-proxy's per-message `sendmsg` split [read: wl-proxy/src/trans.rs:195-236, 292-304 @e5d9e59]; proposal !492 — [wayland!492](https://gitlab.freedesktop.org/wayland/wayland/-/merge_requests/492).
- Neutralisation candidate, compositor side verified for Mutter 51.0: `data_offer_receive(mime_type, fd)` looks the mime type up in the current selection's mime types and, when it is not found, does only `close (fd)` [read: `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/mutter-51.0/src/wayland/meta-wayland-data-offer.c:89-122`]. Rewriting the mime string of a `wl_data_offer.receive` in place to one that is not offered therefore turns the request into "close this fd" while it still consumes exactly one fd at the same queue position. — [mutter](https://gitlab.gnome.org/GNOME/mutter/-/blob/51.0/src/wayland/meta-wayland-data-offer.c)

### Inferences
- The fd-assignment problem exists only for REMOVING or DELAYING a message that has fds. Forwarding, in-place rewriting of bytes and dropping fd-less messages never need a count, because the fd queue passes through untouched and in order.
- In-place neutralisation needs no knowledge of the fds of earlier messages in the batch, which is exactly what dropping lacks. Requirement: the replacement consumes the same number of fds and the compositor disposes of them harmlessly. For `receive` requests of the selection protocols the replacement is the same request with a non-offered mime type (verified for Mutter's `wl_data_offer` only; primary selection and other compositors not checked). The string may need a different length; changing the message length is fine since bytes are re-framed, fds are not touched.
- For compositor -> client fd events there is a general neutral form only where the client ignores content, none identified here; the proxy can instead keep the event and replace nothing, or rely on protocol knowledge (the event direction has just `keymap`, `send`, `format_table`, `icc_file`, lease fds, `fenced_release`).
- Holding a fd-carrying message back has the same count problem as dropping it. Holding is safe without counts only if everything after it in that direction is held as well (order of bytes and fds preserved, nothing overtakes) [inferred from the order rule].
- Inserting a fd-less message is always safe. Inserting a message WITH an fd requires knowing how many queued fds belong to earlier messages, i.e. the same problem; it is safe when the proxy's fd queue for that direction is empty and the sender delivers fds no later than their message bytes, which libwayland does (fds go out with or before the first byte of the flush that contains the message) [inferred from src/connection.c:447-506, 624-637 @f2ecaa6].
- A hybrid that matches the stated goal ("forward everything, touch only known messages"): track object ids -> interface only for interfaces that have fd-carrying messages or that the filter acts on; for every batch, the fd count of all messages on tracked interfaces is exact, and for a message on an untracked object the count is unknown. Dropping a known fd-carrying message is then exact iff no message of an untracked interface precedes it in the fd-ambiguous window; otherwise fall back to in-place neutralisation or refuse. To shrink "untracked" to "truly unknown", ship the fd table of section 4 and treat any interface absent from the compiled-in XML set as unknown. waypipe is the closest existing design (known table + pass-through), minus the fallback.
- Confirmation asked for: I found no technique in any project or upstream discussion that determines the fd count of a message of an unknown interface on today's wire format between unmodified libwayland peers. The known ways around are those listed above; all avoid the question instead of answering it.

### Gaps
- Whether GTK/Chrome as data SOURCE or other compositors treat a non-offered mime type in `receive` harmlessly was not checked; only Mutter's handler was read.
- No written source documents "neutralise in place" or "track only fd-carrying definitions" as a design; both are my derivations.
- Linux `AF_UNIX` stream semantics for where SCM_RIGHTS fds surface relative to bytes in `recvmsg` (the basis of Obenour's proposal) were not verified in kernel source here.
