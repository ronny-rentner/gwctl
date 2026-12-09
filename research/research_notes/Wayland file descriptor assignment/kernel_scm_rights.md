# Linux kernel semantics of SCM_RIGHTS on AF_UNIX SOCK_STREAM as seen by a receiver, and levers of a proxy

Sources and tags used below:

- Kernel source read: **v7.3.6** (stable tag, same as the running kernel `7.3.6+deb14-amd64`), fetched from
  `https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/plain/<path>?h=v7.3.6`, local copies in
  `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/research-src/kernel/src/` (file names with `/` replaced by `_`).
  Tag: `[read: file:line @7.3.6]`. Browsable: <https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/tree/net/unix/af_unix.c?h=v7.3.6>
- Man pages read locally: Linux man-pages 6.9.1 (unix(7) dated 2024-06-15). Tag: `[man: page]`. Online: <https://man7.org/linux/man-pages/man7/unix.7.html>
- Experiments: `/home/ronny/Projects/py/gwctl/gwctl-wayland-api/build/research-src/kernel/tests/scm_rights_experiments.py`, full output in `out.txt` next to it,
  run on kernel 7.3.6+deb14-amd64, Python 3.14.10, only socketpairs and pipes. Tag: `[experiment: (x)]` with the section letter of the script.
- `[inferred]` = my conclusion from the above. `[from memory]` = not verified in this session.

Terms: "skb" = one kernel buffer in the receiver's queue. "fd skb" = an skb that carries a file descriptor list (`UNIXCB(skb).fp`).
"S" / "E" = stream offset of the first byte / one past the last byte of an fd skb.

## 1. unix_stream_sendmsg: to which skb(s) are the fds of one sendmsg attached?

### Takeaway
All fds of one sendmsg are attached to the **first** skb of that sendmsg only; every sendmsg creates new skbs (no appending to an earlier skb), so the fds sit exactly at the stream offset where the sendmsg's data starts.

### Cited Findings
- The send loop allocates a fresh skb per iteration and queues it at the tail; there is no code path that appends to an existing queued skb. `[read: net/unix/af_unix.c:2425-2501 @7.3.6]`
- `/* Only send the fds in the first buffer */ err = unix_scm_to_skb(&scm, skb, !fds_sent); ... fds_sent = true;` `[read: net/unix/af_unix.c:2451-2456 @7.3.6]`; `unix_scm_to_skb` attaches `scm->fp` only if `send_fds`. `[read: af_unix.c:1990-2004]`
- All SCM_RIGHTS cmsgs of one sendmsg are merged into one list (`scm_fp_copy` appends to the same `scm_fp_list`), max `SCM_MAX_FD` = 253 per sendmsg, else EINVAL. `[read: net/core/scm.c:69-127, 191-197; include/net/scm.h:18 @7.3.6]` `[man: unix(7) "SCM_MAX_FD has the value 253"]`
- skb size per iteration: `min(len - sent, (sk_sndbuf >> 1) - 64, SKB_MAX_HEAD(0) + UNIX_SKB_FRAGS_SZ)`, `UNIX_SKB_FRAGS_SZ = PAGE_SIZE << get_order(32768)`; `sk` is the **sender's** socket. `[read: af_unix.c:2321, 2434-2438 @7.3.6]`
- Measured: one sendmsg of 100000 bytes with 2 fds, default SO_SNDBUF 212992: first recv returns 36544 bytes with both fds, second recv 63456 bytes without fds. So the first skb is 36544 bytes here. `[experiment: (g1)]`
- A sendmsg with fds but 0 data bytes on a stream socket returns 0 and the fds are silently dropped (loop `while (sent < len)` never runs, then `scm_destroy`). `[read: af_unix.c:2425, 2512]` `[experiment: (j): "sendmsg of 0 bytes with 1 fd returned 0 | scm_fds: 0 FIONREAD=0"]`. unix(7): "At least one byte of real data should be sent when sending ancillary data. On Linux, this is required to successfully send ancillary data over a UNIX domain stream socket." `[man: unix(7)]`
- A partial (nonblocking) send returns `sent ?: err`; the fds went out with the first skb already. `[read: af_unix.c:2526]` `[experiment: (g4): sender SO_SNDBUF=4608, sendmsg of 20000 returned 4480; recv1 = 2240 bytes with fd, recv2 = 2240 bytes without]`
- With MSG_OOB the OOB byte is a separate last skb and gets the fds only if no data skb was sent before it (`queue_oob(..., fds_sent)`). `[read: af_unix.c:2324-2336, 2503-2509]`

### Inferences
- For a libwayland flush (a few KB, up to 28 fds) the whole sendmsg is one skb as long as it is <= min(sndbuf/2 - 64, 36544) bytes, so "first skb" = "whole sendmsg". `[inferred]` from the size formula and (g1).
- The kernel stores no per-fd position inside the skb: the fd list is a property of the skb, not of a byte. Nothing finer than "start of this sendmsg" exists in the kernel. `[inferred]` from `struct scm_fp_list` `[read: include/net/scm.h:30-42]` and `UNIXCB(skb).fp`.

### Gaps
- none

## 2. unix_stream_read_generic: when does a read stop, what is glued, when are fds delivered?

### Takeaway
A non-peek recvmsg glues bytes of any number of earlier fd-less skbs **in front of** an fd skb, takes the fds the moment it touches the fd skb (even for 0 or 1 byte of it), and stops at the end of that fd skb; it never returns fds of two sendmsgs. So fds mark the END side barrier, not the start: bytes before the sendmsg's start can be in the same recvmsg, bytes after its first skb cannot.

### Cited Findings
Non-peek path, per skb in queue order `[read: af_unix.c:2964-3106 @7.3.6]`:
- `chunk = min(unix_skb_len(skb) - skip, size)`, copy, `UNIXCB(skb).consumed += chunk`. `[read: 3052-3064]`
- Fds are detached into the call's scm **before** checking whether the skb was fully read: `if (UNIXCB(skb).fp) { scm_stat_del(sk, skb); unix_detach_fds(&scm, skb); }`. `[read: 3068-3071]` So the fds are delivered with the first read that touches the fd skb; the rest of the skb stays queued without fds.
- If the skb is not fully consumed: `break`. `[read: 3075-3078]`
- If fully consumed: unlink, then `if (scm.fp) break;`. `[read: 3079-3085]` Otherwise continue with the next skb `while (size)`. `[read: 3106]`
- There is **no** check before reading an skb whether it carries fds while earlier fd-less bytes were already copied; the only pre-read stop is the credentials check (see section 5). `[read: 3031-3039]`
- The loop is `do { ... } while (size)`, so it runs once even for a zero-length buffer: chunk = 0, fds are detached, skb not consumed, break. `[read: 2964, 3052-3078, 3106]`

Experiments:
- (a) send "AAAA"+[P1,P2], send "BBBB"+[P3], recv(100) twice: `recv1: data=b'AAAA' fds=['P1', 'P2']`, `recv2: data=b'BBBB' fds=['P3']`. One recvmsg never returns fds of two sends. `[experiment: (a)]`
- (b1) "aaaa" (no fds), "B"+[P1], "cccc" (no fds), recv(100) twice: `recv1: data=b'aaaaB' fds=['P1']`, `recv2: data=b'cccc' fds=[]`. Identical to the unix(7) example. `[experiment: (b1)]`
- (b2) "11","22","33" fd-less, "FFFF"+[P1,P2], "44": `recv1: data=b'112233FFFF' fds=['P1', 'P2']`, `recv2: data=b'44' fds=[]`. `[experiment: (b2)]`
- (c1) "WXYZ"+[P1,P2], 1-byte recvs: `recv1: data=b'W' fds=['P1', 'P2']`, recv2..4: `X`,`Y`,`Z` each `fds=[]`. Fds come with the first byte. `[experiment: (c1)]`
- (c2) "aaa", "FFF"+[P1], "ccc", 1-byte recvs: offsets 0-2 `fds=[]`, `offset 3: data=b'F' fds=['P1']`, offsets 4-8 `fds=[]`. The fds arrive exactly at the stream offset of the sendmsg start. `[experiment: (c2)]`
- (c3) same queue, 4-byte recvs: `recv1: data=b'aaaF' fds=['P1']`, `recv2: data=b'FFcc' fds=[]`, `recv3: data=b'c'`. Once the fds are taken, the rest of the fd skb is glued with later skbs like any fd-less data. `[experiment: (c3)]`
- (d) remainder of an fd skb whose fds were already taken is glued with a following fd skb: queue "aaaa", "BBBBBB"+[P1,P2], "cc"+[P3]: `recv(5): data=b'aaaaB' fds=['P1', 'P2']`, `recv(100): data=b'BBBBBcc' fds=['P3']`. `[experiment: (d)]`
- (c4) zero-length recvmsg with a control buffer, head skb "FFF"+[P1]: `recv(0): data=b'' fds=['P1']`, FIONREAD stays 3, fdinfo `scm_fds: 1` -> `scm_fds: 0`, then `recv(100): data=b'FFF' fds=[]`. `[experiment: (c4)]`
- (c5) zero-length recvmsg, head skb fd-less "aaa", second "FFF"+[P1]: `recv(0): data=b'' fds=[]`; after `recv(3): data=b'aaa' fds=[]`: `recv(0): data=b'' fds=['P1']`. A non-peek zero-length recvmsg only looks at the head skb. `[experiment: (c5)]`
- (g2) "aaa" fd-less then sendmsg of 100000 with fd: `recv1: <36547 bytes> fds=['P1']`, `recv2: <63456 bytes> fds=[]`. The read stops at the end of the first skb of the large sendmsg. `[experiment: (g2)]`

Man pages:
- unix(7): "When receiving from a stream socket, ancillary data forms a kind of barrier for the received data. For example, suppose that the sender transmits as follows: (1) sendmsg(2) of four bytes, with no ancillary data. (2) sendmsg(2) of one byte, with ancillary data. (3) sendmsg(2) of four bytes, with no ancillary data. Suppose that the receiver now performs recvmsg(2) calls each with a buffer size of 20 bytes. The first call will receive five bytes of data, along with the ancillary data sent by the second sendmsg(2) call. The next call will receive the remaining four bytes of data." `[man: unix(7), "Ancillary messages"]`
- unix(7) BUGS/NOTES: "To pass file descriptors or credentials over a SOCK_STREAM socket, you must send or receive at least one byte of nonancillary data in the same sendmsg(2) or recvmsg(2) call." `[man: unix(7)]` Contradicted on the receive side by (c4): a zero-length recvmsg received the fds on 7.3.6.

### Inferences
- Rule set for a non-peek recvmsg `[inferred]` from the code and (a)-(d):
  1. It returns the fds of at most one fd skb = at most one sendmsg.
  2. If it returns fds and the buffer was **not** filled, the returned data ends exactly at E, the end of that fd skb (end of the sendmsg if the sendmsg fit one skb).
  3. The returned data may start before S (earlier fd-less bytes, or the fd-less remainder of an earlier fd skb). The receiver cannot see S from a single large read.
  4. If the buffer was filled, the fd skb may be only partially read; its remainder comes later without any marker.
  5. A recvmsg without fds contains no first byte of any fd skb whose fds are still unclaimed.
- The zero-length-recvmsg behaviour is an implementation property of the `do/while` loop, not documented; unix(7) says the opposite. `[inferred]`

### Gaps
- No LWN article or mailing list thread was consulted; everything here is from source, man pages and experiments.

## 3. MSG_PEEK, SO_PEEK_OFF

### Takeaway
A peek returns duplicates of the fds of the **next fd skb at or after the peek position, regardless of the buffer size** (even zero), leaves the fds queued, and its data stops at the end of that fd skb; this gives E non-destructively but not S.

### Cited Findings
- Peek branch: `if (UNIXCB(skb).fp) unix_peek_fds(&scm, skb); sk_peek_offset_fwd(sk, chunk); if (UNIXCB(skb).fp) break;` else move to the next skb with `goto again`, which bypasses the `while (size)` condition, so the walk continues with chunk = 0 after the buffer is full until an fd skb or the queue end. `[read: af_unix.c:3086-3105 @7.3.6]`
- `unix_peek_fds` duplicates the list (`scm_fp_dup`), the skb keeps its fds. `[read: af_unix.c:1965-1970]` Source comment: "It is questionable, see note in unix_dgram_recvmsg." `[read: 3087]`
- SO_PEEK_OFF is supported for unix sockets (`.set_peek_off = sk_set_peek_off`), the offset skips whole skbs: `while (skip >= unix_skb_len(skb)) { skip -= ...; skb = next }`. `[read: af_unix.c:998, 2962, 3021-3027; net/core/sock.c:1288-1298; include/net/sock.h:735-757]` `[man: socket(7) SO_PEEK_OFF]`
- (e1) queue "aaa", "FFF"+[P1], "ccc", "GGG"+[P2]: `peek1: data=b'aaaFFF' fds=['P1']`, `peek2: data=b'aaaFFF' fds=['P1']` (each peek installs new fd numbers), `scm_fds: 2`, then `recv1: data=b'aaaFFF' fds=['P1']`, `recv2: data=b'cccGGG' fds=['P2']`. `[experiment: (e1)]`
- (e2) queue "aaa","bb","FFFF"+[P1],"ccc"; peek with buffer n = 0..11 and **no control buffer**: every n from 0 to 11 gives `flags=MSG_CTRUNC`, data grows to `b'aaabbFFFF'` at n=9 and stays 9 bytes for n=10, 11; afterwards `scm_fds: 1` (fds still queued). Then `recv(5): data=b'aaabb' fds=[]`, `recv(100): data=b'FFFF' fds=['P1']`, `recv(100): data=b'ccc'`. `[experiment: (e2)]`
- (e3) same queue, SO_PEEK_OFF = k, zero-length and 1-byte peeks without control buffer: k = 0..8 `flags=MSG_CTRUNC`, k = 9..11 `flags=0` (fd skb occupies offsets 5..8). `[experiment: (e3)]`
- (e4) after a partial read took the fds, a peek of the remainder returns no fds: `recv(1): data=b'F' fds=['P1']`, `peek(100): data=b'FFF' fds=[]`. `[experiment: (e4)]`
- recvmsg(2): "MSG_PEEK: This flag causes the receive operation to return data from the beginning of the receive queue without removing that data from the queue." Nothing about ancillary data. `[man: recvmsg(2)]`

### Inferences
- `recvmsg(MSG_PEEK, large buffer, msg_control = NULL)` answers non-destructively and without installing fds: "is an unclaimed fd batch queued (MSG_CTRUNC)?" and "at which offset does its first skb END (returned length)?". With a control buffer it also yields the fd count, at the cost of installing duplicates that must be closed. `[inferred]` from (e1), (e2)
- Peek cannot locate S: the MSG_CTRUNC/fd result is the same for every buffer size and every peek offset < E. `[inferred]` from (e2), (e3)
- Peek with SO_PEEK_OFF = k and no fds reported means: no unclaimed fd skb ends after offset k. `[inferred]` from (e3)

### Gaps
- none

## 4. MSG_CTRUNC, control buffer too small, read()/splice()

### Takeaway
Fds that do not fit the control buffer of the recvmsg that touches the fd skb are closed and gone; the same holds for read()/recv() and splice(). The proxy must pass a control buffer for 253 fds on every non-peek read.

### Cited Findings
- `fdmax = min(scm_max_fds(msg), scm->fp->count)`; installs `fdmax` fds, sets `MSG_CTRUNC` if `i < scm->fp->count`, then `__scm_destroy(scm)` drops the rest. `[read: net/core/scm.c:347-352, 378-427 @7.3.6]`
- No control buffer: `if (!msg->msg_control) { if (... scm->fp ...) msg->msg_flags |= MSG_CTRUNC; scm_destroy(scm); return false; }`. `[read: net/core/scm.c:525-535]`
- unix(7): "If the buffer used to receive the ancillary data containing file descriptors is too small (or is absent), then the ancillary data is truncated (or discarded) and the excess file descriptors are automatically closed in the receiving process." and "If no buffer is provided for incoming ancillary data (i.e., the msg_control field of the msghdr structure supplied to recvmsg(2) is NULL), then the incoming ancillary data is discarded. In both of these cases, the MSG_CTRUNC flag will be set in the msg.msg_flags value returned by recvmsg(2)." Also: fds exceeding RLIMIT_NOFILE "are automatically closed in the receiving process". `[man: unix(7)]`
- recvmsg(2): "MSG_CTRUNC indicates that some control data was discarded due to lack of space in the buffer for ancillary data." `[man: recvmsg(2)]`
- (f1) send 3 fds, control space for 1: `recv(2): data=b'FF' fds=['T1'] flags=MSG_CTRUNC`, `recv(100): data=b'FF' fds=[]`, `write ends gone: T1=False T2=True T3=True`. `[experiment: (f1)]`
- (f2) no control buffer: `recv(1, no cmsg buffer): data=b'F' fds=[] flags=MSG_CTRUNC`, next recv no fds, `T4=True` (closed). `[experiment: (f2)]`
- (f3) `os.read(1)` on the fd skb: `b'F'`, `T5=True` (closed). `[experiment: (f3)]`
- splice: `unix_stream_splice_read` uses the same generic read with `msg == NULL`, which ends in `scm_destroy(&scm)`. `[read: af_unix.c:3182-3201, 3109-3122]` (i): `spliced 2 bytes: b'FF'; scm_fds: 0; write end gone: T6=True`. `[experiment: (i)]`
- SO_RIGHTS_NOTRUNC (85, new unix-only option, inherited by accepted sockets): only changes what happens when the LSM hook `security_file_receive` rejects a file: the error code is written into the fd slot instead of ending the list. `[read: af_unix.c:921-930, 962-967, 1755; net/core/scm.c:354-376, 573; /usr/include/asm-generic/socket.h:153]` It does not change the buffer-too-small behaviour. `[inferred]`

### Gaps
- cmsg(3) contains no statement about truncation of SCM_RIGHTS (searched for "truncat": no hit). `[man: cmsg(3)]`

## 5. SO_PASSCRED "never glue messages from different writers", SO_PASSRIGHTS

### Takeaway
SO_PASSCRED/SO_PASSPIDFD make a read stop between skbs of different writers (pid/uid/gid), not between sendmsgs of the same process, so it adds no boundary for one client; SO_PASSRIGHTS=0 on the receiver makes the peer's fd-carrying sendmsg fail with EPERM.

### Cited Findings
- `if (check_creds) { /* Never glue messages from different writers */ if (!unix_skb_scm_eq(skb, &scm)) break; } else if (unix_may_passcred(sk)) { unix_skb_to_scm(skb, &scm); check_creds = true; }`; equality = pid, uid, gid, secdata. `[read: af_unix.c:3031-3039, 2048-2055, 804-807 @7.3.6]`
- Credentials are stored per skb when sender or receiver has SO_PASSCRED/SO_PASSPIDFD; pid is `task_tgid(current)`, so threads of one process compare equal. `[read: af_unix.c:2025-2046]`
- SO_PASSRIGHTS (83): `sk->sk_scm_rights = valbool`, unix sockets only, default 1. `[read: net/core/sock.c:1582-1587; af_unix.c:1118]` Sender side: `if (UNIXCB(skb).fp && !other->sk_scm_rights) { ...; err = -EPERM; }`. `[read: af_unix.c:2485-2489]`
- (h) receiver SO_PASSRIGHTS=0: `send with fds: EPERM`, `fd-less send returned 4`. `[experiment: (h)]`

### Inferences
- Because the check at 2485 happens per skb after the data was copied but before queueing, the first skb (the one with fds) is rejected, so nothing of that sendmsg is queued and the sender gets EPERM for the whole call. `[inferred]`; (h) shows the error, not the absence of queued bytes.
- SO_PASSRIGHTS is no information lever, only a way to forbid fd passing. `[inferred]`

### Gaps
- No experiment with two writer processes for the "different writers" rule (not relevant for one client process per connection).

## 6. FIONREAD/SIOCINQ, SO_INQ, SIOCATMARK, fdinfo, sock_diag

### Takeaway
For stream sockets FIONREAD/SIOCINQ and the SCM_INQ cmsg report the byte count of the whole queue, not of the first skb; no ioctl exposes skb or sendmsg boundaries. `/proc/<pid>/fdinfo/<fd>` shows `scm_fds`, the number of fds queued and still unclaimed on that socket.

### Cited Findings
- `unix_inq_len`: `if (sk->sk_type == SOCK_STREAM) return READ_ONCE(unix_sk(sk)->inq_len);` (sum over all skbs, maintained on send/recv); only for SOCK_DGRAM it is the first skb's length. `[read: af_unix.c:3253-3276, 2494, 3074 @7.3.6]`
- unix(7): "SIOCINQ: For SOCK_STREAM sockets, this call returns the number of unread bytes in the receive buffer. ... Alternatively, you can use the synonymous FIONREAD". `[man: unix(7)]`
- SO_INQ (84) on unix stream sockets adds a `SCM_INQ` cmsg with the remaining `inq_len` to each recvmsg. `[read: af_unix.c:952-960, 3110-3119]`
- (d): after fd-less send of 4: `FIONREAD=4 scm_fds: 0`; after send of 6 with 2 fds: `FIONREAD=10 scm_fds: 2`; after send of 2 with 1 fd: `FIONREAD=12 scm_fds: 3`; `recv(5): data=b'aaaaB' fds=['P1','P2'] SCM_INQ=7 | FIONREAD=7 scm_fds: 1`; `recv(100): data=b'BBBBBcc' fds=['P3'] SCM_INQ=0`. Sender side: `SIOCOUTQ=2304` (truesize of 3 small skbs), sender fdinfo `scm_fds: 0`. `[experiment: (d)]`
- fdinfo: `seq_printf(m, "scm_fds: %u\n", nr_fds)` with `nr_fds = u->scm_stat.nr_fds` of the socket; incremented in `scm_stat_add(other, skb)` on send, decremented when the fds are detached on receive. `[read: af_unix.c:894-916, 2057-2077, 2491, 3068-3070]`
- SIOCATMARK exists only for the MSG_OOB byte (`CONFIG_AF_UNIX_OOB=y` on this kernel) and answers whether the head skb is the OOB skb. `[read: af_unix.c:3320-3349; /boot/config-7.3.6+deb14-amd64]` unix(7) still says "UNIX domain stream sockets do not support the notion of out-of-band data", which is outdated. `[man: unix(7)]`
- sock_diag (`CONFIG_UNIX_DIAG=m`): `UNIX_DIAG_RQLEN` reports `unix_inq_len` (bytes) / `unix_outq_len` for non-listening sockets; the skb count (`qlen`) is reported only for listening sockets (pending connections). `[read: net/unix/diag.c:96-109 @7.3.6]`

### Inferences
- No ioctl, sockopt, fdinfo or sock_diag attribute exposes the number of queued skbs, their sizes or which skb holds fds. `[inferred]` from reading `unix_ioctl`, `unix_setsockopt`, `unix_show_fdinfo`, diag.c attribute list (lines 138-165).
- `scm_fds` going from n to m across a read is equivalent to counting the fds the read returned; it adds nothing a control buffer does not give, but allows asking "any unclaimed fds queued at all?" without a recvmsg. `[inferred]`
- SIOCOUTQ on the sender's socket is the sum of skb truesizes (2304 = 3 x 768 in (d)); a proxy holding a dup of the client's end (socketpair/WAYLAND_SOCKET setup) could watch it, but truesize depends on data size, so it is not a reliable skb counter. `[inferred]`, not tested further.

### Gaps
- sock_diag not exercised experimentally (read only).

## 7. Can a receiver find the exact byte offset where a batch of fds was attached? Only sendmsg boundaries?

### Takeaway
Yes, exactly, but only by non-peek reads: the fds are returned by the recvmsg that consumes (or, zero-length, sits on) the first byte of the sendmsg's first skb. Reading in exact pieces and noting which piece returns fds, or probing with a zero-length recvmsg before each piece, yields S; peek/FIONREAD yield only E. This is a sendmsg boundary, never a per-message assignment.

### Cited Findings
- 1-byte reads: fds arrive at offset S exactly. `[experiment: (c2)]`
- Zero-length non-peek recvmsg with control buffer returns the fds iff the head-of-queue skb carries unclaimed fds, consuming no data. `[experiment: (c4), (c5)]` `[read: af_unix.c:3052-3078, 3106]`
- Exact-size read up to S followed by a large read returns exactly the fd skb: `recv(5) exact: data=b'aaabb' fds=[]`, `recv(100): data=b'FFFF' fds=['P1']`, `recv(100): data=b'ccc'`. `[experiment: (e2)]`
- Large peek without control buffer gives E (9 = end of "FFFF") and MSG_CTRUNC, fds stay queued. `[experiment: (e2)]`
- All fds of the sendmsg are in one list on the first skb; no position inside the skb. `[read: af_unix.c:2451-2456; include/net/scm.h:30-42]`

### Inferences
- Procedure A (frame-level, no protocol definitions, but needs the generic Wayland wire framing of 8-byte header with size field): read each message with exact-size buffers (header, then body), always with a 253-fd control buffer. A read that returns fds means: the fd-carrying sendmsg started inside the byte range of this read. If the client only ever starts a sendmsg at a message boundary and the proxy reads header and body as two reads, the fds show up on the header read of the first message of that sendmsg. `[inferred]`
- Procedure B: before each exact read, a zero-length recvmsg with control buffer; fds returned = a sendmsg with these fds starts exactly at the current stream position. Relies on undocumented behaviour. `[inferred]` from (c4), (c5)
- Procedure C (bounds only, one syscall): large peek, `msg_control = NULL`: MSG_CTRUNC and length L mean the next unclaimed fd batch belongs to a sendmsg whose first skb ends at L; its start is somewhere in [0, L). A following large non-peek read returns the same L bytes plus the fds. `[inferred]` from (e2)
- What S and E give: the extent of the first skb of the fd-carrying sendmsg, which is the whole sendmsg when it is <= min(sender sndbuf/2 - 64, 36544) bytes (36544 measured on this machine, 4096-byte pages). The fds belong to "some messages at or after S" as far as the kernel is concerned; which of the several messages inside [S, E) each fd belongs to is not recorded anywhere in the kernel. `[inferred]`
- Sendmsg boundaries of fd-less sendmsgs are not observable by the receiver at all (they are glued, (b2)). `[inferred]`
- A byte-by-byte or message-by-message reading proxy changes nothing for the sender: there is no back-channel from the receiver's read sizes to the sender's skb layout. `[inferred]` from the send path, section 8.

### Gaps
- Whether the sender (libwayland) always starts a sendmsg at a message boundary and puts fds in the same sendmsg as their messages is outside this kernel research.

## 8. Other levers of a proxy that owns the listening socket and the compositor connection

### Takeaway
No lever on the proxy's own sockets changes how the peer's sendmsg is split or exposes more than section 7: skb sizes depend only on the sender's SO_SNDBUF, the receiver's SO_RCVBUF is ignored for stream sockets, a SOCK_SEQPACKET listener rejects a SOCK_STREAM client with EPROTOTYPE, sockmap drops fds, and hooks that see each sendmsg (LSM/tracing BPF) need privileges.

### Cited Findings
- Split size and blocking use the sender's `sk->sk_sndbuf` (`sock_alloc_send_pskb(sk, ...)`); the stream send path never reads the receiver's `sk_rcvbuf`. `[read: af_unix.c:2425-2501 @7.3.6]`
- (g3) receiver SO_RCVBUF set to minimum (2304): `sendmsg of 100000 returned 100000`, `recv1: <36544 bytes> fds=['P1']`, `recv2: <63456 bytes>`; identical to default buffers. `[experiment: (g3)]`
- (g4) SO_SNDBUF minimum on the **sender's** socket (reads back 4608): skbs of 2240 bytes (= 4608/2 - 64), nonblocking sendmsg of 20000 returns 4480, a second sendmsg with fds gets EAGAIN, fds only on the first 2240-byte skb. `[experiment: (g4)]` Minimum: `SOCK_MIN_SNDBUF = TCP_SKB_MIN_TRUESIZE * 2`. `[read: include/net/sock.h:2627-2629; net/core/sock.c:1338-1355]`
- SOCK_SEQPACKET listener, SOCK_STREAM client on a pathname socket: `err = -EPROTOTYPE; if (sk->sk_type != type) goto sock_put;` in `unix_find_bsd`. `[read: af_unix.c:1239-1241 @7.3.6]` unix(7): "EPROTOTYPE Remote socket does not match the local socket type (SOCK_DGRAM versus SOCK_STREAM)." `[man: unix(7)]` Not run as an experiment (constraint: socketpairs only).
- sockmap/sk_skb on unix stream: `unix_stream_read_skb` dequeues one whole skb per call (so a verdict program sees skb = sendmsg-piece boundaries) but calls `unix_orphan_scm(sk, skb)` first, which destroys the skb's fds. `[read: af_unix.c:2872-2916, 2079-2083; net/core/skmsg.c:1248-1251 @7.3.6]`
- cgroup BPF hooks in af_unix.c are address hooks only: `BPF_CGROUP_RUN_PROG_UNIX_CONNECT_LOCK` (connect), `UNIX_SENDMSG_LOCK` (dgram sendmsg with address), `UNIX_RECVMSG_LOCK` (msg_name), getname. None in `unix_stream_sendmsg`. `[read: af_unix.c:1532, 1651, 1918-1921, 2116, 2622, 3046]`
- LSM hooks on the path: `security_unix_stream_connect` (connect), `security_file_receive` per received file at install time. `[read: af_unix.c:1737; net/core/scm.c:362]` This kernel has `CONFIG_BPF_LSM=y` and `bpf` in the active LSM list (`/sys/kernel/security/lsm`: lockdown,capability,landlock,yama,selinux,tomoyo,bpf,ipe,ima,evm). `[read: /boot/config-7.3.6+deb14-amd64, /sys/kernel/security/lsm]`
- io_uring recvmsg goes through the socket's recvmsg and only adds `msg_get_inq` (remaining byte count -> `IORING_CQE_F_SOCK_NONEMPTY`); no boundary information. `[read: io_uring/net.c:778-780, 880-881, 1087 @7.3.6]` io_uring fds cannot be passed via SCM_RIGHTS. `[read: net/core/scm.c:117-121]`
- /proc and sock_diag: see section 6 (`scm_fds` count, byte counts only).

### Inferences
- If the proxy creates the client's socket itself (socketpair handed over via WAYLAND_SOCKET) it can set SO_SNDBUF on the client's end before handing it over; that only makes skbs smaller (>= 2240 bytes) and sends partial/EAGAIN earlier; the fds stay on the first skb of each sendmsg, so no finer assignment results. For a client that connect()s to the proxy's listening socket, the proxy cannot set the client's SO_SNDBUF. `[inferred]` from (g4) and the send path
- sk_msg (sendmsg-side sockmap programs) and a generic `security_socket_sendmsg` LSM hook called once per sendmsg from `sock_sendmsg`: `[from memory]`, not read in this session (net/socket.c not fetched); sk_msg is TCP-only `[from memory]`. A BPF LSM or fentry program on `unix_stream_sendmsg` would see every sendmsg with its length and cmsg, i.e. true sendmsg boundaries including fd-less ones, but loading needs CAP_BPF/CAP_SYS_ADMIN-level privileges `[from memory]`; it still gives sendmsg boundaries, not per-message fd assignment. `[inferred]`
- Abstract-namespace sockets: lookup goes through a hash that takes the socket type (`unix_abstract_hash(sunaddr, addr_len, type)`), so a type mismatch there ends as "not found" (ECONNREFUSED) rather than EPROTOTYPE. `[inferred]`, only the function signature at af_unix.c:215 and the call at 1261-1269 were read. Wayland uses pathname sockets.
- splice() and plain read()/recv() must never be used by the proxy on these sockets: both close fds silently (section 4). `[inferred]` from (f3), (i)

### Gaps
- `net/socket.c` (generic `security_socket_sendmsg`), sk_msg applicability to AF_UNIX and BPF privilege requirements were not read; marked `[from memory]`.
- No experiment for SEQPACKET-vs-STREAM connect or for abstract sockets.
- No LWN/LKML sources consulted.
