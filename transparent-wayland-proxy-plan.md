# Replace wl-proxy in gwctl-wayland-proxy with a transparent forwarder

## Purpose

`gwctl-wayland-proxy` is built on the wl-proxy library, which ends the Wayland connection on each side and writes every message anew. It numbers objects separately per side, hides every protocol that is not compiled in and caps protocol versions. A new protocol or version needs a rebuild.

The goal is a proxy that behaves like a stateful packet filter: it forwards all bytes and file descriptors unchanged and touches only the messages a rule names.

Not started. The wl-proxy version works for the clipboard rule and stays in use until this is worth doing.

## Background

`research/reports/Wayland file descriptor assignment.md` holds the research this plan rests on, with sources.

A Wayland message carries an object number, an opcode and its length, but no type name and no count of file descriptors. File descriptors travel beside the byte stream in one queue; the receiver takes the next one whenever a message it decodes needs one. Only their order is defined. Neither libwayland, the kernel nor the protocol lets a proxy find out which file descriptor belongs to which message, and nothing makes the sender send messages separately.

## Forwarding

- Two sockets per program: one to the program, one to the compositor. Object numbers stay the same on both sides.
- Forward bytes and file descriptors in the order received. A file descriptor never leaves later than the last byte of its message.
- Read every time with a control buffer for 253 file descriptors, never with `read()` or `splice()`, which close them. Send at most 28 file descriptors per `sendmsg` and at least one byte with any file descriptor.
- Stop reading from one side while the socket of the other side is full.

## What a rule may do

| Operation | Needs protocol definitions |
|---|---|
| Forward | no |
| Rewrite the bytes of a message in place | no |
| Drop a message without file descriptors | only of that message |
| Insert a message without file descriptors | no |
| Hold a message together with everything after it in that direction | no |
| Drop a message with file descriptors, or hold it alone | yes |
| Insert a message with a file descriptor | yes, unless no file descriptor is waiting ahead of its message |

A dropped or inserted message must not create or delete an object, or the two sides no longer agree on the object numbers.

An inserted message must name an object that still exists: forget an object when its destroy message passes.

The clipboard rule drops `wl_data_device.set_selection` and inserts `wl_data_source.cancelled`, which are in the rows without definitions. It also inserts `wl_data_source.send` with a pipe, which is in the last row.

## Protocol definitions

Read the standard protocol XML files from a directory at start. A new protocol is added by copying its file there; a protocol without a file is still forwarded unchanged.

Take three facts from each file:

- which arguments of a message are file descriptors,
- which arguments create an object, and of which type,
- which messages destroy an object.

With these, follow the type of every object from `wl_registry.bind`, which carries the type name as text, and free a number on `wl_display.delete_id` or a destroy message.

`/usr/share/wayland/wayland.xml` and `/usr/share/wayland-protocols/` are installed by the Debian packages `libwayland-dev` and `wayland-protocols`. Private protocols such as `gtk-shell.xml` are copied once from the Mutter or GTK source.

About 33 messages in the published protocols carry a file descriptor, each exactly one, except `wp_security_context_manager_v1.create_listener` with two.

## Limit

A protocol that has no file in the directory and carries file descriptors stays invisible. The proxy counts wrong when it drops or inserts a message with a file descriptor in the same send as such a message.

## Open questions

- Patch filterway or wlproxy, or write the forwarder in `gwctl-wayland-proxy`. filterway uses blocking sockets; wlproxy reads at most 8 file descriptors per read and closes every file descriptor received so far when it drops a message.
- Whether a file descriptor from GNOME can wait ahead of its message when the proxy inserts `wl_data_source.send`. libwayland sends one ahead only when more than 4096 bytes are queued in one flush.
- Which messages with file descriptors Chrome uses on Mutter, including `gtk_primary_selection` and its GPU process.
