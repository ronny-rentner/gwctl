# Only message signatures assign Wayland fds

A protocol-agnostic proxy cannot learn which `SCM_RIGHTS` fds belong to which message, and it cannot make Chrome or Mutter send one message per `sendmsg`. The wire format fixes only fd **order**; libwayland 1.26 sends the fds of a whole flush as one flat prefix on the flush's first `sendmsg`; the kernel records fds per skb, so a receiver sees at best where an fd-carrying `sendmsg` started. No socket option, ioctl, protocol request, environment variable or build option changes this from outside the sending process. The fd count of a message comes from its XML signature and from nowhere else. The count is needed only when a message that has fds is dropped, held alone, or when a message with an fd is inserted; forwarding, rewriting bytes in place and dropping fd-less messages leave the fd queue untouched. The workable design is therefore: forward fds strictly in order, drop only messages known to carry no fds, neutralise fd-carrying messages in place, and carry signatures only for the roughly 33 fd-carrying messages that exist in published protocols. No existing proxy or upstream proposal does better on today's wire format.

Evidence marks used below: **[read]** = read in source or documentation at the cited version; **[measured]** = experiment on kernel 7.3.6, script `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/research-src/kernel/tests/scm_rights_experiments.py`; **[inferred]** = conclusion drawn from read or measured facts; **[memory]** = not verified.

## The wire format fixes fd order, never fd position

**[read]** The specification says an `fd` argument "is not stored in the message buffer, but in the ancillary data", that "the protocol does not specify the exact position of the ancillary data in the stream, except that the order of file descriptors is the same as the order of messages and `fd` arguments within messages", and that fds "may arrive earlier or later than the corresponding data bytes" ([Protocol.md @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/doc/book/src/Protocol.md)). The header holds object id, size and opcode; it has **no fd count**, and argument types are "inferred implicitly from the xml specification". The paragraph was added by MR !194 in 2021 ([wayland!194](https://gitlab.freedesktop.org/wayland/wayland/-/merge_requests/194)).

**[read]** The libwayland receiver is stricter than the spec. It appends every received fd to one FIFO (`fds_in`) and pops one per `fd` argument at demarshal time; an empty FIFO at that moment is an immediate `EINVAL` ("file descriptor expected") that kills the connection, with no waiting for a late fd ([connection.c @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/src/connection.c), lines 1055-1068). Its control buffer holds 28 fds and it never checks `MSG_CTRUNC`.

**[inferred]** Rules for the proxy's own sends follow: an fd may go out early but never after the last byte of its message; order must be kept exactly; at most 28 fds per `sendmsg`. Dropping message bytes without their fds, or the reverse, shifts every later fd by one position, and the receiver reports nothing until the FIFO runs dry.

## libwayland sends each flush's fds as one flat prefix

### Sender code

**[read]** `wl_connection` keeps bytes and fds in independent ring buffers (`out`, `fds_out`); nothing links an fd to a message. `wl_closure_send` queues a message's fds **before** its bytes. `wl_connection_flush` puts up to `MAX_FDS_OUT` = 28 queued fds into one `SCM_RIGHTS` cmsg on the first `sendmsg`, together with all queued bytes; with 28 or more fds pending, those 28 ride on a single byte ([connection.c @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/src/connection.c), lines 446-509, 624-637, 1431-1461). Implicit flushes happen only at 4096 queued bytes or 28 queued fds; everything else is an explicit call by the application.

**[inferred]** Fds therefore leave with or before their message's bytes, never after. They leave *earlier* than their own message in three cases: the 4096-byte flush (the new message's fds go with the bytes of earlier messages), the 28-fd case, and a partial `sendmsg`. Inside one flush the cmsg carries no per-message information.

### No knob for one message per send

**[read]** The buffer-size APIs clamp to a minimum of 4096 and set capacity, not the flush trigger; `getenv` calls and `meson_options.txt` contain nothing about buffering; `protocol/wayland.xml` has no request or event about flushing ([wayland-server.c @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/src/wayland-server.c), [wayland.xml @1.26.0](https://gitlab.freedesktop.org/wayland/wayland/-/blob/1.26.0/protocol/wayland.xml)). Extension protocols were not searched.

**[inferred]** A peer influences batching only by not reading, which makes it coarser. Even an application flushing after every message gives no 1:1 mapping once a flush hits `EAGAIN`.

### Mutter 51 and Chromium

**[read]** Mutter flushes in exactly one place, `wl_display_flush_clients` in the `prepare` function of its GLib Wayland source, and raises the maximum buffer to 1 MiB ([meta-wayland.c @51.0](https://gitlab.gnome.org/GNOME/mutter/-/blob/51.0/src/wayland/meta-wayland.c), lines 128-139, 957). **[inferred]** All events for one client within one main-loop iteration leave as one batch with all their fds in one cmsg.

**[read]** Chromium builds its own libwayland by default (`use_system_libwayland = false`) and at HEAD `a7d5e5c` pins commit `87cc8a8`, which is tag 1.26.0 ([features.gni](https://chromium.googlesource.com/chromium/src/+/a7d5e5cbac5358345f601c2d01cf3b78e7ef9096/third_party/wayland/features.gni)). The installed Chrome 159.0.8154.58 has no `libwayland` `NEEDED` entry and contains libwayland's log string. Chromium calls plain `wl_display_flush` after request groups and before reads, never per message, and never changes the buffer size; `wl_data_offer.receive` is followed directly by a flush. **[inferred]** `LD_PRELOAD` or a system library update does not reach Chrome, and the proxy must expect multi-message, multi-fd sends from it. Not determined: the libwayland revision in the Chrome 159 branch, and the GPU process's Wayland path.

## The kernel exposes where a sendmsg starts, nothing finer

**[read]** `unix_stream_sendmsg` attaches all fds of one `sendmsg` to its **first skb** only and never appends to an earlier skb; at most 253 fds per call ([af_unix.c @v7.3.6](https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/tree/net/unix/af_unix.c?h=v7.3.6), lines 2425-2501). On the read side, fds are detached the moment a non-peek read touches the fd skb, and the read stops at the end of that skb (lines 2964-3106).

**[measured]** One `recvmsg` never returns the fds of two sends. Earlier fd-less bytes are glued in front: queue `aaaa`, `B`+fd, `cccc` reads as `aaaaB`+fd, then `cccc`, matching the example in [unix(7)](https://man7.org/linux/man-pages/man7/unix.7.html). With 1-byte reads the fds arrive exactly on the first byte of the fd-carrying send. A zero-length non-peek `recvmsg` with a control buffer returns the fds if and only if the head skb carries them, consuming no data; this contradicts unix(7) and is undocumented. `MSG_PEEK` returns duplicates of the next fd batch for any buffer size and reveals the end of its first skb, not its start. A 100000-byte send splits at 36544 bytes with the fds on the first piece.

**[inferred]** Reading in exact message-sized pieces locates the start of each fd-carrying `sendmsg`. Combined with libwayland's send order this yields one usable fact: **fds received at stream offset S belong to messages that end after S**; which of them, the kernel does not record. Demi Marie Obenour's proposal in issue #98 to rely on `recvmsg` boundaries needs senders that emit one `sendmsg` per fd-carrying message, which libwayland does not ([wayland#98](https://gitlab.freedesktop.org/wayland/wayland/-/issues/98)).

### Levers of a proxy that owns both sockets

| Lever | Result | Evidence |
|---|---|---|
| Receiver `SO_RCVBUF` | ignored by the stream send path; split unchanged | read, measured |
| Sender `SO_SNDBUF` (only settable when the proxy creates the socket, `WAYLAND_SOCKET`) | smaller skbs (min 2240 bytes), earlier `EAGAIN`; fds stay on the first skb | measured, inferred |
| `SOCK_SEQPACKET` listener | stream client gets `EPROTOTYPE` | read |
| `SO_PASSCRED` | read stops between different writer processes only | read |
| `SO_PASSRIGHTS=0` | peer's fd-carrying send fails with `EPERM` | read, measured |
| `FIONREAD`, `SO_INQ`, sock_diag | byte count of the whole queue | read, measured |
| `/proc/<pid>/fdinfo` `scm_fds` | number of unclaimed queued fds | read, measured |
| sockmap / `sk_skb` | sees skb boundaries but destroys the fds | read |
| io_uring | no boundary information | read |
| BPF LSM / fentry on `unix_stream_sendmsg` | true `sendmsg` boundaries, still no per-message assignment; needs `CAP_BPF`-level privilege | memory, inferred |

**[read, measured]** Fds that do not fit the control buffer are closed; `read()`, `recv()` without control buffer and `splice()` close them silently; a `sendmsg` with fds and zero data bytes drops the fds ([scm.c @v7.3.6](https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/tree/net/core/scm.c?h=v7.3.6)). The proxy must read every time with room for 253 fds and send at least one byte with any fd.

## No existing proxy assigns fds to unknown messages

**[read]** Eleven wire-level proxies fall into three groups.

| Group | Projects | Treatment of unknown messages |
|---|---|---|
| Full parsers | [wl-proxy](https://github.com/mahkoh/wl-proxy), [wl-mitm](https://github.com/PeterCxy/wl-mitm/blob/fd1f9da/src/codec.rs#L17), [sommelier](https://chromium.googlesource.com/chromiumos/platform2/+/4b562cd/vm_tools/sommelier/sommelier.cc), [wayland-proxy-virtwl](https://github.com/talex5/wayland-proxy-virtwl/blob/4123710/README.md) | made impossible: unknown globals hidden, or connection terminated (wl-mitm) |
| Fd-order forwarders | [filterway](https://github.com/andrewbaxter/filterway/blob/b6a8870/src/main.rs#L571), [wayland-firewall](https://github.com/wochap/wayland-firewall/blob/bfa5f63/openspec/specs/protocol-filtering/spec.md), [wheelproxy](https://github.com/larsoyd/wheelproxy/blob/0c86cbc/wheelproxy.c#L373), [Mozilla wayland-proxy](https://github.com/stransky/wayland-proxy/blob/14d4caa/src/wayland-proxy.cpp), [wldbg](https://github.com/mchalupa/wldbg/blob/a443a4f/src/wldbg.c#L362), wlhax | never assign; drop only registry `global`, `global_remove`, `bind` |
| Parser with pass-through | [waypipe](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/9ae2be4/src/tracking.rs#L1169) | forwards "assuming no fds are attached"; hides fd-carrying globals it cannot handle, caps versions of fd-relevant ones |

wl-mitm states the reason in a comment: "there is no way for us to tell that all fds here belong to the current message without actually loading the Wayland XML protocols". The one project that guesses, [powerman/wlproxy](https://github.com/powerman/wlproxy/blob/3eff183/vibecode/src/lib.rs#L389), closes every fd accumulated so far when it drops a message; **[inferred]** this desynchronises the stream whenever the batch holds fds of later messages. libwayland-client solves the same problem for destroyed proxies only with signatures (`wl_zombie.fd_count[opcode]`).

**[read]** Upstream acknowledges the defect in [wayland#98](https://gitlab.freedesktop.org/wayland/wayland/-/issues/98), open since 2019 under label Protocol-next. The only implementation, draft [wayland!492](https://gitlab.freedesktop.org/wayland/wayland/-/merge_requests/492) with an 8-bit fd count in the header, is by its author's statement a proof of concept. waypipe tags fd counts into spare opcode bits between its two instances, and wl-proxy cuts its own `sendmsg` calls per message; both work only between cooperating endpoints.

### Fd type inspection detects, it does not assign

**[read]** No project attributes fds by type. waypipe C classifies with `fstat` into file, pipe-like or unknown, uses it as a plausibility check inside handlers of known messages, and notes "we cannot at the moment reliably identify a dmabuf" ([shadow.c @v0.9.2](https://gitlab.freedesktop.org/mstoeckl/waypipe/-/blob/v0.9.2/src/shadow.c#L351)). **[inferred]** Types overlap heavily across messages (memfds for pools, keymaps and tables; pipes for every selection protocol), and a type yields no count for an unknown message. Inspection can prove a desync for a known message, for example `st_size` against the size argument of `wl_shm.create_pool`; a match proves nothing. `/proc/self/fd` links, `F_GET_SEALS` and dma-buf detection were not tested.

## About 33 messages carry fds, and three designs need no count

**[read]** A script over the XML files counted `<arg type="fd">`. Core Wayland has 2 of 72 requests and 2 of 62 events ([wayland.xml](https://gitlab.freedesktop.org/wayland/wayland/-/blob/f2ecaa6/protocol/wayland.xml)); [wayland-protocols @309f384](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/tree/309f384) adds 7 distinct requests and 7 distinct events out of 526 and 381; the 121 further XML files in [wl-mitm's set](https://github.com/PeterCxy/wl-mitm/tree/fd1f9da/proto) add 9 requests and 6 events. Every one carries exactly one fd except `wp_security_context_manager_v1.create_listener` with two.

| Direction | Core | wayland-protocols |
|---|---|---|
| Requests | `wl_shm.create_pool`, `wl_data_offer.receive` | `zwp_linux_buffer_params_v1.add`, `wp_linux_drm_syncobj_manager_v1.import_timeline`, `zwp_linux_surface_synchronization_v1.set_acquire_fence`, `wp_security_context_manager_v1.create_listener`, `zwp_primary_selection_offer_v1.receive`, `ext_data_control_offer_v1.receive`, `wp_image_description_creator_icc_v1.set_icc_file` |
| Events | `wl_keyboard.keymap`, `wl_data_source.send` | `zwp_linux_dmabuf_feedback_v1.format_table`, `zwp_linux_buffer_release_v1.fenced_release`, `zwp_primary_selection_source_v1.send`, `ext_data_control_source_v1.send`, `wp_drm_lease_device_v1.drm_fd`, `wp_drm_lease_v1.lease_fd`, `wp_image_description_info_v1.icc_file` |

Not enumerated: `gtk_primary_selection`, Mutter-private protocols, and which of these globals Mutter 51 advertises and Chrome binds.

### What each operation requires

| Operation | Fd count needed | Basis |
|---|---|---|
| Forward, fds in order and never late | no | read (spec order rule) |
| Rewrite bytes in place, also with changed length | no | inferred |
| Drop a message with zero fds by definition | no | read (wayland-firewall spec) |
| Insert an fd-less message | no | inferred |
| Hold a message together with everything after it in that direction | no | inferred |
| Drop or hold alone a message that has fds | yes, for it and every earlier message sharing the pending fds | inferred |
| Insert a message with an fd | yes, unless no fds are pending | inferred |

### Drop only fd-less messages

**[read]** wayland-firewall states it as a requirement: filtered registry messages "carry zero fds by protocol definition", and when a batch mixes them with fd-carrying messages the proxy "SHALL forward all fds". **[inferred]** This needs a signature only for the message being dropped, and for an unknown interface that signature is exactly what is missing, so the rule covers known fd-less messages only.

### Neutralise in place

**[read]** Mutter 51's `data_offer_receive` looks the mime type up in the current selection and, when it is not offered, does only `close (fd)` ([meta-wayland-data-offer.c @51.0](https://gitlab.gnome.org/GNOME/mutter/-/blob/51.0/src/wayland/meta-wayland-data-offer.c), lines 89-122). **[inferred]** Rewriting the mime string of a `wl_data_offer.receive` to a non-offered one turns the request into "close this fd" while it still consumes one fd at the same queue position; the proxy needs no knowledge of earlier messages' fds. No source documents this design. Verified for Mutter's `wl_data_offer` handler only; primary selection, other compositors and a general neutral form for fd-carrying events are open.

### Definitions only for fd-carrying messages

**[inferred]** Ship the (interface, opcode, fd count) table above and track object id to interface only for those interfaces and the ones the filter acts on. Every message on a tracked interface then has an exact count. For a libwayland sender a second fact follows from "fds never leave after their bytes": if the proxy reads in exact message-sized pieces and holds no unattributed fd when a message's last byte arrives, that message carries none. Ambiguity is thus confined to messages of untracked interfaces read while unattributed fds are pending; dropping a known fd-carrying message is exact unless such a message precedes it in that window, and then the proxy falls back to neutralisation or refuses. waypipe is the closest existing design, without the fallback. What stays uncovered are private and future protocols; hiding unknown globals closes that gap at the price of protocol-agnosticism, and capping versions of fd-relevant globals, as waypipe does, guards against new fd-carrying messages on known interfaces.

## Conclusion

"Protocol-agnostic" and "drops or holds fd-carrying messages" exclude each other on today's wire format; the choice is how little protocol knowledge to carry. One table of about 33 entries plus object tracking for those interfaces covers every published protocol, and in-place neutralisation removes the need to count for the clipboard requests that matter with Chrome on Mutter. The kernel's contribution is narrower than issue #98 hopes: it pins the start of each fd-carrying `sendmsg`, which helps only as the lower bound "these fds belong to messages ending after this offset".

Three things should be verified before building on this: which fd-carrying globals Chrome actually binds on Mutter 51 (including `gtk_primary_selection` and the GPU process), how Mutter's primary-selection `receive` treats a non-offered mime type, and the "no pending fd means no fd for this message" rule against a real Chrome session, since it rests on reading libwayland's send path rather than on measurement.
