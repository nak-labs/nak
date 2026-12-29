# The `nak/1` Protocol

`nak/1` is the client-to-server application protocol for the `nak` URI scheme. It delivers signed `.nak` applications, application catalogs, debug symbol tables, unary queries, mutations, and server-to-client byte streams. It runs over QUIC v1 (RFC 9000), with TLS 1.3 (RFC 8446) over TCP as the fallback. Both transports negotiate the ALPN identifier `nak/1`.

| Field | Value |
| :--- | :--- |
| Protocol | `nak/1` |
| ALPN string | `nak/1` |
| ALPN byte sequence | `0x6E 0x61 0x6B 0x2F 0x31` |
| Default port | `443` (UDP for QUIC, TCP for fallback) |
| Wire version | `1` |
| Document version | 1 |
| Date | 2026-12-30 |
| Status | Implemented in NAK v0.3.0 |
| Contact | Petros Papatheodorou `<naklabs.org@gmail.com>` |
| Change controller | NAK Labs (Petros Papatheodorou `<naklabs.org@gmail.com>`) |
| Registered version | `https://github.com/nak-labs/nak/blob/nak-1-protocol-1/docs/nak-1-protocol.md` |
| Latest version | `https://github.com/nak-labs/nak/blob/main/docs/nak-1-protocol.md` |

All multi-byte integer fields in this protocol use little-endian byte order, unless stated otherwise (such as DER fields in X.509 certificates).

The key words MUST, MUST NOT, SHOULD, and MAY in this document are to be interpreted as described in BCP 14 (RFC 2119, RFC 8174) when they appear in all capitals.

The rules and limits in this document apply to every client and server. Values described as reference values are the choices of NAK (`nak` and `nakd`) and may differ in another implementation.

## Scope

This specification defines the wire protocol between a `nak` client and a `nak/1` server so independent implementations can interoperate.

The following topics are outside this document.

- The `nak` URI syntax, normalization, key pinning store, and DNS rebinding rules are defined in [The `nak` URI Scheme](uri-scheme.md).
- The plain-socket reverse-proxy hop between `nakd --upstream` and backend processes does not use TLS, ALPN, or mux framing and is documented in [`nakd/README.md`](../nakd/README.md) section 2.
- The `rv32im` guest execution model, sandbox memory map, guest syscalls, `.sym` line syntax, and asset index internals are separate from the transport protocol.

## Transports, TLS 1.3, and ALPN

### Transport Binding

A `nak/1` server listens on UDP and TCP on the same host and port (default `443`). A client connects over QUIC v1 (RFC 9000) and may fall back to TLS 1.3 (RFC 8446) over TCP when QUIC is blocked or fails.

### TLS 1.3 Profile

Both transports use TLS 1.3 only. Earlier TLS versions are rejected.

- Both sides negotiate the ALPN identifier `nak/1`. A peer may also offer identifiers of other versions. This document applies to a connection that selected `nak/1`, and a connection without a selected identifier MUST be aborted before any application byte.
- Clients send TLS SNI when connecting to a DNS hostname.
- Client certificate authentication is not used.
- The server presents exactly one end-entity certificate and no intermediate certificates.
- Server handshake signatures use `SignatureScheme::ED25519` (`0x0807`) only. Any other signature scheme is rejected.

### Resumption and 0-RTT Early Data

On QUIC, session resumption and 0-RTT early data are permitted. The server may issue TLS 1.3 NewSessionTicket messages and QUIC `NEW_TOKEN` frames. A server MUST accept each ticket for at most one connection and MUST NOT accept it after the `notAfter` of the delegation certificate.

On the TCP fallback, session resumption and 0-RTT early data are disabled. A server MUST reject a request of a known operation carrying `REQ_FLAG_0RTT` on TCP as a protocol violation.

### QUIC Stream Mapping

Each request and its response use one bidirectional QUIC stream that the client opens. This version uses no unidirectional streams, no streams opened by a server, and no QUIC datagrams. Stream counts, flow-control windows, and the idle timeout come from the QUIC transport parameters of each side, and a peer sends only what the transport parameters of the other side allow.

## Server Authentication

`nak/1` authenticates a server with the Ed25519 public key of its publisher. It does not use the Web PKI. The server presents a single canonical DER-encoded X.509v3 leaf certificate that delegates TLS handshake signing from the publisher's active Ed25519 key to the server's Ed25519 key.

### Canonical Delegation Certificate

The certificate MUST satisfy the exact DER structure below. Parsers reject non-canonical lengths, duplicate extensions, unexpected tags, and certificates larger than `16384` bytes. Implementations can enforce canonical encoding by re-encoding the parsed `tbsCertificate` fields, with the raw bytes of the further extensions, and comparing the output byte-for-byte with the received `tbsCertificate` slice.

1. Outer `SEQUENCE` containing `tbsCertificate`, `signatureAlgorithm` (Ed25519 OID `1.3.101.112`, encoded as `30 05 06 03 2B 65 70`), and `signatureValue` (`BIT STRING` with 0 unused bits and 64-byte Ed25519 signature over the exact `tbsCertificate` DER bytes).
2. `tbsCertificate` `SEQUENCE` containing these fields in order.
   - `version` explicit `[0] INTEGER 2` (X.509 v3).
   - `serialNumber` minimal big-endian positive `INTEGER` fitting in an unsigned 64-bit value (nonzero, at most 9 content bytes with a leading `0x00` only when the high bit of an 8-byte value is set).
   - `signature` algorithm identifier for Ed25519 (`30 05 06 03 2B 65 70`).
   - `issuer` single RDN containing Common Name (`2.5.4.3`) encoded as UTF8String `nak-delegation-v1`. This fixed issuer separates delegations from `.nak` image signatures made by the same key.
   - `validity` `SEQUENCE` of `notBefore` and `notAfter` in whole UTC seconds ending with `Z`. Years before 2050 use `UTCTime` (`YYMMDDHHMMSSZ`). Years 2050 through 9999 use `GeneralizedTime` (`YYYYMMDDHHMMSSZ`). `notBefore` MUST be strictly less than `notAfter`. The maximum value is `99991231235959Z` (Unix second `253402300799`), which represents no expiration.
   - `subject` empty `SEQUENCE` (`30 00`).
   - `subjectPublicKeyInfo` Ed25519 algorithm identifier followed by a `BIT STRING` (0 unused bits) with the 32-byte server Ed25519 public key.
   - `extensions` explicit `[3] SEQUENCE` containing `SubjectAlternativeName`, `AuthorityKeyIdentifier`, an optional key-chain extension, and any further extensions, in that exact order.
3. `SubjectAlternativeName` (`2.5.29.17`) marked critical (`BOOLEAN TRUE`). It has between 1 and `8` entries.
   - Tag `0x82` (`dNSName`) for lowercase ASCII letters, digits, and hyphens in labels of 1 to 63 bytes, with no leading or trailing hyphen, total length 1 to 253 bytes. The final label MUST NOT consist solely of ASCII digits and MUST NOT begin with `0x`.
   - Tag `0x87` (`iPAddress`) with length 4 (IPv4) or 16 (IPv6).
4. `AuthorityKeyIdentifier` (`2.5.29.35`) non-critical, containing only `keyIdentifier` (`[0]`, 32 bytes) equal to the active 32-byte Ed25519 publisher public key.
5. Optional key-chain extension with OID `2.25.99354029547267441069601160263402906978` (DER `06 14 69 81 95 BE F1 F6 DF 9E C2 AB E7 B6 B2 9C 9C B9 9E A7 CA 62`), non-critical, whose `OCTET STRING` value is the raw publisher key chain described below.
6. Further extensions, which this version does not define. Each one is a `SEQUENCE` of an OID and an `OCTET STRING`, without a `critical` field. The OID is not empty, and each of its subidentifiers has its shortest encoding. Their OIDs MUST differ from the three above and MUST be in strictly ascending order, compared byte by byte on the DER value of the OID, where a shorter OID comes before a longer one that starts with it.

A client MUST ignore a further extension that it does not know. It MUST reject a certificate whose further extensions break the rules above, which includes every extension with an encoded `critical` field.

### Publisher Key Chain

A publisher can rotate its offline signing key while keeping its first key (the genesis key) as its stable identity. A key chain consists of the 32-byte genesis public key followed by `1` to `128` links. Each link is 96 bytes, consisting of a 32-byte new Ed25519 public key followed by a 64-byte Ed25519 signature from the preceding key. The maximum chain length is `32 + 128 * 96 = 12320` bytes.

Link `i` (counting from `1`) signs the 82-byte message formed by concatenating these fields.

- The 14-byte domain prefix `nak-rotate-v1\0` (`6E 61 6B 2D 72 6F 74 61 74 65 2D 76 31 00`)
- The 32-byte genesis public key
- The 4-byte little-endian unsigned link index `i`
- The 32-byte new public key of link `i`

All keys in a chain (genesis and every link) MUST be distinct. The final key in the chain MUST equal the active publisher public key of the carrier (either `AuthorityKeyIdentifier` in a delegation certificate or `NakHeader.pubkey` in a `.nak` image). If no key chain is present, the genesis key equals the active key.

A client that remembers a publisher SHOULD store the longest chain it verified. It MUST then refuse a delegation or an image whose chain does not have the stored active key at its stored position. This is how a rotation retires the old key.

### Verification Rules

A client MUST perform all checks below during the TLS 1.3 handshake.

1. Reject a certificate message that contains any intermediate certificate.
2. Parse and canonically validate the delegation certificate DER.
3. Verify the publisher Ed25519 signature over `tbsCertificate` using strict verification. Strict verification is the check of RFC 8032 without the cofactor, with `S` below the group order, and it rejects a small-order public key or `R`.
4. Check the current Unix timestamp `now` satisfies `not_before <= now < not_after`.
5. If a key chain is present, verify every link signature strictly and confirm the chain ends at `publisher_pubkey`.
6. Reject the certificate if `publisher_pubkey` or any key in the chain equals `LOCAL_VIEWER_KEY`, the key of the Markdown viewer inside NAK (`9b45c8871fcc5c315af901113ea3d948615c88c6a86f18ba531247d89ab60e86`), whose seed is publicly known.
7. Confirm at least one SAN matches the target DNS name (ASCII case-insensitive) or IP literal.
8. If an expected genesis key is known (from a `nak-key` URI parameter or a stored pin), confirm the verified genesis key equals it.
9. Verify the TLS 1.3 `CertificateVerify` Ed25519 signature strictly against `server_pubkey`.

When a TLS 1.3 session resumes on QUIC, the ticket carries the prior leaf certificate. Clients and servers bound resumption validity to `not_after` so an expired delegation cannot be reused.

## TCP Multiplexer Framing

When running over TLS 1.3 on TCP, the decrypted byte stream carries multiplexed frames. Each exchange uses one logical bidirectional stream that the client opens. Stream ids start at `1`, and each new stream MUST have a higher id than every stream opened before it. A client may skip ids, for example when it cancels a request before sending it. Servers do not open streams. Stream `0` is reserved for connection-level frames.

### Frame Header

Every frame starts with an 8-byte little-endian `MuxFrameHeader`.

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | `4` | `stream_id` | Stream identifier (`0` for connection frames, `1` and up for client streams) |
| `4` | `4` | `kind_and_len` | High 4 bits (`28..32`) are the frame `kind`. Low 28 bits (`0..28`) are `field` (`0..=0x0FFF_FFFF`) |

Only `HEADERS`, `DATA`, and optional frames carry payload bytes immediately after the 8-byte header. All other frame kinds have zero payload bytes.

### Frame Kinds

| Kind | Name | `stream_id` | `field` meaning | Rules |
| :--- | :--- | :--- | :--- | :--- |
| `0` | `DATA` | `>= 1` | Payload length (`1..=65536`) | Must follow `HEADERS` on server-to-client streams. Consumes stream credit (and connection credit on client-to-server) |
| `1` | `FIN` | `>= 1` | Must be `0` | Clean half-close of the sender side. On client-to-server, ends the request without closing the TCP write side |
| `2` | `RESET` | `>= 1` | Error code (`ERR_*` or `0x100..=0x1FF`) | Aborts the sender side of the stream |
| `3` | `STOP` | `>= 1` | Error code (`ERR_*`) | Asks the peer to stop sending on the stream. The receiver drops unsent data and retains the stream slot until it replies with `RESET` |
| `4` | `CREDIT` | `0` or `>= 1` | Byte delta (`>= 1`) | Adds flow-control credit. On `stream_id == 0`, only servers send it to replenish client request credit |
| `5` | `HEADERS` | `>= 1` | Payload length (`1..=max`) | First `HEADERS` from client opens the stream (strictly increasing `stream_id`). Max `8272` bytes from client, max `72` bytes from server (at most `2` server `HEADERS` per stream) |
| `6` | `PING` | `0` | Must be `0` | Liveness probe. Receiver replies with `PONG` |
| `7` | `PONG` | `0` | Must be `0` | Reply to `PING` |
| `8..=11` | Unassigned | | | A fatal connection error |
| `12..=15` | Optional | Any | Payload length (`0..=65536`) | Reserved for optional frames, which this version does not define |

### Normative Mux Rules and Error Handling

- A client MUST send a stream's opening `HEADERS` frame before any other frame for that stream.
- A client MUST NOT send `CREDIT` on stream `0`.
- A server MUST send at least one `HEADERS` frame before sending `DATA` or `FIN` on a stream, and MUST NOT send more than two `HEADERS` frames on one stream.
- A peer MUST NOT send `HEADERS`, `DATA`, or `FIN` after sending `FIN` or `RESET` on that stream, and MUST NOT send `DATA` past granted stream or connection credit.
- A peer ignores `RESET`, `STOP`, and `CREDIT` frames on a stream that is already closed, since they can cross the closing frames of the other side.
- A receiver that does not know an optional frame kind MUST skip its payload and ignore its `stream_id`. The frame uses no credit and changes no stream.
- A peer treats an unassigned frame kind, a bad field value, an out-of-range length, a frame on a stream that was not opened, `HEADERS`, `DATA`, or `FIN` on a closed stream, and credit past its limit as a fatal connection error. It sends TLS `close_notify` and closes the TCP socket.
- Clients send `FIN` frames to finish requests and keep the TCP write side open, because a TCP write shutdown closes the connection before the server reply arrives.
- A peer closes a connection after `60` seconds without received bytes. A client that waits for a response sends `PING` often enough to stay below that limit.

### Mux Limits and Flow Control

The TCP mux has no settings exchange, so both sides start from the same fixed values. A peer that exceeds one of these limits causes a fatal connection error.

| Limit | Value |
| :--- | :--- |
| Max concurrent open or half-closed streams | `128` |
| Initial request credit of a stream | `65536` bytes |
| Max unused request credit of a stream | `8272 + 16 MiB` (`16785488` bytes) |
| Initial and max unused request credit of the connection | `0x0FFF_FFFF` (`268435455` bytes) |
| Initial response credit of a stream | `0` bytes |
| Max unused response credit of a stream | `64 MiB` (`67108864` bytes) |
| Max `DATA` payload per frame | `65536` bytes |

Request `HEADERS` and `DATA` payload bytes use both the stream credit and the connection credit. Response `DATA` payload bytes use the stream credit only, and response `HEADERS` use no credit. Frame headers do not count.

A server cannot send response `DATA` before the client grants credit, so a client sends a `CREDIT` frame for the stream right after its opening `HEADERS` frame.

The reference client sends `PING` every `15` seconds while it waits for a response. The reference server resets a response with `ERR_BUSY` after `60` seconds without credit.

## Wire Messages and Operations

QUIC streams and TCP mux streams transport the same application message bytes. The first byte of every client stream is `wire_version` (`1` for `nak/1`). The second byte is `wire_op` (`1..=6`).

A client ends its side of the stream (`FIN`) after the last byte of the request. A server resets a request with an unknown `wire_op` or an unknown flag bit with `ERR_UNSUPPORTED` and leaves the connection open. It checks `wire_op` first and `flags` second, does not read the fields after an unknown one, and does not start the request. On a known `wire_op`, the rules of `REQ_FLAG_0RTT` come before the check of the unknown bits. A `wire_op` of `0` is a protocol violation.

A server treats any other header that breaks the rules below, or bytes after the declared request length, as a protocol violation and closes the connection. Metadata pairs that break their rules get `OUTCOME_GATEWAY_ERROR` with `TRANSPORT_ERR_INVALID_ARG`.

### Operations

| `wire_op` | Name | Request header | Allowed `flags` | `slug_len` | `path_len` | `meta_len` | `body_len` | 0-RTT eligible |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `1` | `OPEN_APP` | `Flight1RequestHeader` (40 B) | `0` or `REQ_FLAG_0RTT` | None | `1..=4096` | None | None | Yes |
| `2` | `LIST_APPS` | `RequestHeader` (16 B) | `0` or `REQ_FLAG_0RTT` | `0` | `0` | `0` | `0` | Yes |
| `3` | `FETCH_SYM` | `RequestHeader` (16 B) | `0` or `REQ_FLAG_0RTT` | `0..=64` | `0` | `0` | `0` | Yes |
| `4` | `QUERY` | `RequestHeader` (16 B) | `0` or `REQ_FLAG_0RTT` | `0..=64` | `1..=4096` | `0..=4096` | `0..=16 MiB` | Only if `meta_len == 0` and total request bytes `<= 16384` |
| `5` | `ACTION` | `RequestHeader` (16 B) | `0` | `0..=64` | `1..=4096` | `0..=4096` | `0..=16 MiB` | No |
| `6` | `STREAM` | `RequestHeader` (16 B) | `0` | `0..=64` | `1..=4096` | `0..=4096` | `0..=16 MiB` | No |

- `OPEN_APP` asks for the application behind a route.
- `LIST_APPS` asks for the catalog of the server, and `FETCH_SYM` for the symbol table of one application.
- `QUERY` reads. It MUST be safe to repeat, since a client can send it again and an attacker can replay it in 0-RTT.
- `ACTION` changes state. A client sends it again only after `TRANSPORT_ERR_BUSY`.
- `STREAM` opens a response of any length that the server writes over time.

`REQ_FLAG_0RTT` is bit `1 << 0` (`0x0001`). A client of this version MUST set all other flag bits to `0`. On `LIST_APPS` and `FETCH_SYM`, `content_type` MUST be `0`.

A valid app slug contains `0` to `64` ASCII bytes drawn from `a-z`, `0-9`, `-`, and `_`. An empty slug selects the server's root application.

The path of `OPEN_APP` is the whole path of the URI, and its first segment can name the application. The path of `QUERY`, `ACTION`, and `STREAM` is relative to the application that `slug` names.

A request path is UTF-8 starting with `/`, with `nak-key` and `#fragment` already stripped. A client MUST NOT send a path that breaks the character and path rules of [The `nak` URI Scheme](uri-scheme.md), and a server may treat such a path as a protocol violation.

### Flight 1 Exchange (`OPEN_APP`)

`Flight1RequestHeader` (40 bytes) is followed immediately by `path_len` UTF-8 bytes of the target route.

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | `1` | `wire_version` | Must be `1` |
| `1` | `1` | `wire_op` | Must be `1` (`OPEN_APP`) |
| `2` | `2` | `flags` | `REQ_FLAG_0RTT` or `0` |
| `4` | `2` | `path_len` | Route byte length (`1..=4096`) |
| `6` | `2` | `client_abi_version` | Newest guest ABI version the client runs. A server refuses `0` and may use the value to pick an image |
| `8` | `32` | `cached_nak_sha256` | SHA-256 of the client's cached `.nak` image for this route, or all zeros |

The server replies with `Flight1ResponseHeader` (8 bytes), followed by `slug_len` UTF-8 bytes of the resolved app slug, followed by `nak_len` bytes of body.

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | `1` | `status` | `FLIGHT1_*` status code |
| `1` | `1` | `flags` | `FLIGHT1_HAS_ROUTE_PAYLOAD` (`1 << 0`) or `0` |
| `2` | `2` | `slug_len` | Resolved app slug length (`0..=64`) |
| `4` | `4` | `nak_len` | Byte length of the `.nak` image or `CatalogBody` (`0` when absent) |

Flight 1 status values and field constraints are listed below.

| Value | Name | `slug_len` | `flags` | `nak_len` | Payload after slug |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `0` | `FLIGHT1_NAK_FOLLOWS` | `0..=64` | `0` or `FLIGHT1_HAS_ROUTE_PAYLOAD` | `160..=MAX_IMAGE_BYTES` | `.nak` image bytes |
| `1` | `FLIGHT1_NAK_UP_TO_DATE` | `0..=64` | `0` or `FLIGHT1_HAS_ROUTE_PAYLOAD` | `0` | None |
| `2` | `FLIGHT1_CATALOG_FOLLOWS` | `0` | `0` | `8..=4 MiB` | `CatalogBody` bytes |
| `3` | `FLIGHT1_NOT_FOUND` | `0` | `0` | `0` | None |
| `4` | `FLIGHT1_RETRY_1RTT` | `0` | `0` | `0` | None (rejects 0-RTT, client resends over 1-RTT) |

`MAX_IMAGE_BYTES` is `160 + 16 MiB + 4 MiB + 512 KiB` (`21495968` bytes).

A server that cannot answer `OPEN_APP` for another reason resets the stream, for example with `ERR_BUSY`.

A server can send the first response of the application right behind the image. That response answers a `QUERY` with the resolved slug, the route without its slug segment, no metadata, `content_type` `0`, and an empty body. It can be any response that such a `QUERY` can get, `OUTCOME_RETRY_1RTT` included when the request came in 0-RTT.

When `FLIGHT1_HAS_ROUTE_PAYLOAD` is set, the stream stays open after the `nak_len` bytes (empty when status is `FLIGHT1_NAK_UP_TO_DATE`). The server then sends the prefetched route response in order, starting with a 12-byte `ResponseHeader`, followed by the route response body bytes, ending with `FIN`. On the TCP mux, `Flight1ResponseHeader` plus `slug` travels in the first server `HEADERS` frame, the `nak_len` bytes travel in `DATA` frames, the `ResponseHeader` travels in the second server `HEADERS` frame, and the route response body travels in subsequent `DATA` frames. On QUIC, all bytes follow sequentially on the same stream.

### Standard Request (`LIST_APPS`, `FETCH_SYM`, `QUERY`, `ACTION`, `STREAM`)

`RequestHeader` (16 bytes) is followed immediately by `slug` (`slug_len` bytes), `path` (`path_len` bytes), packed metadata pairs (`meta_len` bytes), and the request body (`body_len` bytes). On the TCP mux, `RequestHeader`, `slug`, `path`, and metadata travel together inside the single opening `HEADERS` frame, and the body follows in `DATA` frames.

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | `1` | `wire_version` | Must be `1` |
| `1` | `1` | `wire_op` | `2..=6` |
| `2` | `2` | `flags` | `REQ_FLAG_0RTT` or `0` |
| `4` | `2` | `content_type` | Body format tag (`0..=255` reserved, `256..=65535` app-defined) |
| `6` | `2` | `slug_len` | App slug length (`0..=64`) |
| `8` | `2` | `path_len` | Route byte length (`0` or `1..=4096`) |
| `10` | `2` | `meta_len` | Packed metadata byte length (`0..=4096`) |
| `12` | `4` | `body_len` | Exact request body byte length (`0..=16 MiB`) |

Each packed metadata pair consists of a little-endian `u16` `key_len`, a little-endian `u16` `val_len`, `key_len` ASCII key bytes, and `val_len` opaque value bytes. A client request carries at most `32` pairs and at most `4096` total metadata bytes. Metadata keys MUST be non-empty and contain only lowercase ASCII letters, digits, and `-`. Client metadata keys MUST NOT start with the reserved prefix `nak-`.

### Standard Response

Every response to `LIST_APPS`, `FETCH_SYM`, `QUERY`, `ACTION`, or `STREAM` (and every Flight 1 route payload) starts with a 12-byte `ResponseHeader`, followed immediately by the response body bytes. On the TCP mux, `ResponseHeader` travels in a `HEADERS` frame and the body follows in `DATA` frames.

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | `1` | `outcome` | `OUTCOME_*` value (`0..=3`) |
| `1` | `1` | `reserved` | Must be `0` |
| `2` | `2` | `content_type` | Body format tag (`0` on gateway error and retry) |
| `4` | `4` | `code` | Application code, `TRANSPORT_ERR_*` on gateway error, or `0` on retry |
| `8` | `4` | `body_len_hint` | Exact body length (`0..=512 MiB`), or `0xFFFF_FFFF` for unknown/streaming length |

| `outcome` | Name | Rules |
| :--- | :--- | :--- |
| `0` | `OUTCOME_OK` | Application succeeded. On `WIRE_OP_STREAM` with `body_len_hint == 0xFFFF_FFFF`, the body length is unbounded until `FIN` |
| `1` | `OUTCOME_APP_ERROR` | Application returned an error with its own `content_type`, `code`, and body |
| `2` | `OUTCOME_GATEWAY_ERROR` | `content_type` MUST be `0`. `code` MUST be nonzero and MUST NOT be a client-local error code |
| `3` | `OUTCOME_RETRY_1RTT` | Server rejected 0-RTT early data. `content_type`, `code`, and `body_len_hint` MUST all be `0`. Client resends over 1-RTT |

Standard `content_type` tags are listed below.

| Value | Name | Description |
| :--- | :--- | :--- |
| `0` | `CONTENT_BYTES` | Opaque binary bytes |
| `1` | `CONTENT_UTF8` | Plain UTF-8 text |
| `2` | `CONTENT_POD` | Fixed-layout little-endian binary struct |
| `3` | `CONTENT_POSTCARD` | Postcard-serialized binary data |
| `4` | `CONTENT_JSON` | UTF-8 JSON |

Tags `5..=255` are reserved for future protocol definitions. Tags `256..=65535` are defined by each application.

`body_len_hint` can be `0xFFFF_FFFF` on every operation. The body then ends at `FIN`, and only an `OUTCOME_OK` of `STREAM` can go past `512 MiB`. A body that is shorter or longer than an exact `body_len_hint` is an error, and the client discards the response.

`OUTCOME_GATEWAY_ERROR` codes are listed below.

| Code | Name | Meaning |
| :--- | :--- | :--- |
| `1` | `TRANSPORT_ERR_INVALID_ARG` | Malformed request arguments, route, or metadata |
| `2` | `TRANSPORT_ERR_TOO_MANY_OPS` | Concurrent operation limit exceeded |
| `3` | `TRANSPORT_ERR_BUSY` | Queue, gate, or resource pool saturated, and the request did not start |
| `5` | `TRANSPORT_ERR_CONNECT_FAILED` | Connection to the backend failed |
| `6` | `TRANSPORT_ERR_TIMEOUT` | Connection, queue wait, or progress deadline expired |
| `7` | `TRANSPORT_ERR_OVERSIZED` | Response exceeded a byte limit |
| `8` | `TRANSPORT_ERR_RESET_OR_TRUNCATED` | Response of the backend ended before its full body |
| `9` | `TRANSPORT_ERR_NOT_FOUND` | Requested slug, route, or resource is missing |
| `10` | `TRANSPORT_ERR_UPSTREAM_UNAVAILABLE` | Backend failed or disconnected before replying |
| `11` | `TRANSPORT_ERR_RATE_LIMITED` | Client exceeded a rate or concurrency limit |
| `12` | `TRANSPORT_ERR_PROTOCOL_ERROR` | Backend violated the protocol |
| `15` | `TRANSPORT_ERR_REQUEST_TOO_LARGE` | Request body exceeded the memory limit of the server |

Codes `4`, `13`, `14`, and `16` are reserved for local use by a client. Servers MUST NOT send them or `0`. Clients treat any other unknown code as an unknown transport error.

A server MUST send `TRANSPORT_ERR_BUSY` only for a request that it did not start, and a client may send that request again. A stream reset with `ERR_BUSY` gives no such assurance, so a client MUST NOT send an `ACTION` again after it.

### 0-RTT Rules

A client sets `REQ_FLAG_0RTT` only on QUIC streams sent before handshake completion, and only for requests that the table of operations marks as eligible. On QUIC, a server treats a request of a known operation without `REQ_FLAG_0RTT` that arrives before the handshake completes as a protocol violation. A server accepts a request with the flag that arrives after the handshake, since 0-RTT packets can arrive late. A server may reject any 0-RTT request with `FLIGHT1_RETRY_1RTT` (on `OPEN_APP`) or `OUTCOME_RETRY_1RTT` (on other ops), after which the client resends the request without `REQ_FLAG_0RTT` once the handshake completes.

### Catalog Format (`CatalogBody`)

`LIST_APPS` returns `CatalogBody` with `OUTCOME_OK` and `CONTENT_BYTES`. `OPEN_APP` returns `CatalogBody` with `FLIGHT1_CATALOG_FOLLOWS` when the server has no root app and the client requests `/`. Its maximum length is `4 MiB` (`4194304` bytes).

1. `app_count` (`u32`) and `peer_count` (`u32`).
2. `app_count` app entries in strictly ascending byte order of `slug` (no duplicates). Each entry contains these fields in order.
   - `slug_len` (`u16`), `reserved` (`u16`, MUST be `0`), `tlv_len` (`u32`)
   - `NakHeader` (`160` bytes)
   - `payload_hash` (`32` bytes, SHA-256 of `code || rodata || data`)
   - `slug` (`slug_len` UTF-8 bytes, validated slug syntax)
   - `trailing_tlv` (`tlv_len` bytes)
3. `peer_count` peer entries, reserved for `nak` URIs of other servers. A server of this version sends `peer_count` `0`. Each entry contains `url_len` (`u16`, `1..=255`) followed by `url_len` bytes of an ASCII URI.
4. No trailing bytes after the final peer entry.

The outer framing of every catalog entry is strict. If an individual entry's `NakHeader` or `trailing_tlv` uses a newer `abi_version` or cannot be parsed by the client, the client skips that entry and reads the rest of the catalog.

For `FETCH_SYM`, the server returns the `.sym` symbol table bytes with `OUTCOME_OK` and `CONTENT_UTF8` (or `TRANSPORT_ERR_NOT_FOUND`). Clients verify the table's SHA-256 against the signed `TLV_TAG_SYM_HASH` record of the corresponding `.nak` image before using it.

## Minimal `.nak` Signed Envelope

To verify images received in `OPEN_APP` and entries received in `CatalogBody`, a client parses the `.nak` envelope and checks its Ed25519 signature.

A `.nak` file consists of the 160-byte little-endian `NakHeader`, followed by `code_size + rodata_size + data_size` payload bytes (`code`, `.rodata`, `.data`), followed by `trailing_tlv` (at most `512 KiB`).

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | `4` | `magic` | Must be `15 4E 41 4B` (`0x15`, `"NAK"`) |
| `4` | `2` | `abi_version` | Guest ABI version, `1` or higher. A client refuses a version it does not run |
| `6` | `2` | `flags` | Reserved, must be `0` |
| `8` | `4` | `permissions` | Requested capability bitmask. A client does not grant a bit it does not know |
| `12` | `4` | `app_version` | Publisher version (`0..0xFFFF_FFFF`) |
| `16` | `16` | `app_id` | Application identifier |
| `32` | `4` | `entry_offset` | 4-byte-aligned entry offset within `.text` (`< code_size`) |
| `36` | `4` | `code_size` | `.text` byte size (`>= 4`, multiple of `4`) |
| `40` | `4` | `rodata_size` | `.rodata` byte size |
| `44` | `4` | `data_size` | `.data` byte size |
| `48` | `4` | `bss_size` | Zero-initialized `.bss` byte size |
| `52` | `4` | `stack_size` | Call stack byte size |
| `56` | `4` | `frame_arena_size` | Frame Arena byte size |
| `60` | `4` | `heap_size` | Persistent heap byte size |
| `64` | `32` | `pubkey` | Active Ed25519 publisher public key |
| `96` | `64` | `signature` | Ed25519 signature over the signed message |

`trailing_tlv` is a sequence of TLV records, each starting with a little-endian `u16` `tag` and `u32` `len`, followed by `len` value bytes. Tags MUST appear in strictly ascending numeric order. Tag `0` (with or without bit `0x8000`) is reserved and rejected. Bit `0x8000` is the critical bit. A reader MUST reject an image containing an unknown tag with bit `0x8000` set and MUST skip an unknown tag without it.

These tags matter to a client that verifies and lists applications.

| Tag | Name | Critical | Value |
| :--- | :--- | :--- | :--- |
| `0x0001` | `TLV_TAG_TITLE` | No | UTF-8 title (`1..=128` bytes) |
| `0x0002` | `TLV_TAG_DESCRIPTION` | No | UTF-8 description (`1..=512` bytes) |
| `0x0006` | `TLV_TAG_SYM_HASH` | No | 32-byte SHA-256 of the matching `.sym` file |
| `0x8003` | `TLV_TAG_KEY_CHAIN` | Yes | Publisher key chain from genesis key to `NakHeader.pubkey` |

The image format also assigns `0x0005`, `0x0007`, and `0x0008`, which a client can skip.

The Ed25519 signature in `NakHeader.signature` covers the concatenation of these four byte slices.

1. The 7-byte domain prefix `nak-v1\0` (`6E 61 6B 2D 76 31 00`)
2. `NakHeader[0..96]` (every header field before `signature`)
3. `SHA-256(code || rodata || data)` (32 bytes)
4. `trailing_tlv` (exact raw bytes)

Clients verify the signature strictly against `NakHeader.pubkey`, verify any `TLV_TAG_KEY_CHAIN` record against `NakHeader.pubkey`, reject `LOCAL_VIEWER_KEY`, and verify the derived genesis key matches the server's verified genesis key. A client SHOULD refuse an image whose `app_version` is lower than the highest one it accepted for the same genesis key and `app_id`.

## Versioning and Stream Error Codes

Every client stream begins with the 1-byte `wire_version`. This specification defines version `1`.

The ALPN identifier `nak/1` fixes the transport binding, the TLS profile, the delegation certificate with its rule for further extensions, the mux frame header, the first byte of a client stream, and the reset range `0x100..=0x1FF`. An incompatible change of any of these takes a new ALPN identifier.

The wire version covers the messages inside the streams.

- An addition that a receiver of this version ignores or refuses with `ERR_UNSUPPORTED` keeps the wire version. Such additions are a certificate extension without a `critical` field, an operation, a request flag, and an optional mux frame.
- An incompatible change of the messages raises the wire version. An implementation can serve one wire version only.
- From NAK 1.0 on, an incompatible change of the messages takes a new ALPN identifier.

If a server receives a request whose first byte does not match its supported wire version, the server resets that stream with code `0x100 + server_wire_version` (`0x101` for a `nak/1` server) and leaves the connection open. The range `0x100..=0x1FF` is reserved for wire version mismatches on both QUIC and the TCP mux. A client that gets such a reset reads the version of the server from the code and does not repeat the request in the refused version.

The codes below are the application error codes of QUIC `RESET_STREAM`, `STOP_SENDING`, and `CONNECTION_CLOSE`, and the `field` of mux `RESET` and `STOP` frames.

| Code | Name | Meaning |
| :--- | :--- | :--- |
| `1` | `ERR_CANCELLED` | Client cancelled an in-flight request |
| `2` | `ERR_OVERSIZED` | Peer sent more bytes than the frame or response limit |
| `3` | `ERR_PREFETCH_UNUSED` | Client discarded an unused Flight 1 route payload |
| `4` | `ERR_BODY_IGNORED` | Receiver dropped remaining response body bytes |
| `5` | `ERR_VIEW_CLOSED` | Client closed the tab or pane of the request |
| `6` | `ERR_PROTOCOL` | `nak/1` or TCP mux wire violation |
| `7` | `ERR_BUSY` | Server reset a reply or stream due to memory pressure or stalled send |
| `8` | `ERR_UNSUPPORTED` | Server does not know the operation or a flag of the request, and did not start it |
| `0x100..=0x1FF` | `ERR_WIRE_VERSION_BASE + version` | Wire version mismatch carrying the server's version byte |

On QUIC, protocol violations that compromise stream framing close the connection with `ERR_PROTOCOL`. On the TCP mux, protocol violations send TLS `close_notify` and close the TCP socket immediately.

## Security Considerations

- **Publisher-key authentication.** Trust binds to the Ed25519 genesis public key of the publisher. First-visit pinning, hostile `nak-key` links, and DNS rebinding defenses are specified in [The `nak` URI Scheme](uri-scheme.md).
- **Revocation.** A delegation stays valid until its `notAfter`, and there is no revocation list. A key rotation retires a leaked publisher key only for clients that saw the longer chain, so a short validity limits the damage of a leaked server key.
- **Domain separation.** Delegation certificates use issuer CN `nak-delegation-v1`, key rotation links use prefix `nak-rotate-v1\0`, and `.nak` images use prefix `nak-v1\0`. A signature made for one purpose cannot verify for another under the same key.
- **Strict Ed25519 and canonical DER.** Strict signature verification blocks small-order public key and `R` malleability. Canonical DER re-encoding prevents parser differentials and trailing garbage in delegations. An unknown extension passes only without a `critical` field, and the publisher signature covers it.
- **Replay safety of 0-RTT.** On-path attackers can replay TLS 1.3 0-RTT early data. Only operations that read are eligible, tickets are single-use, and a server can ask for any early request again after the handshake.
- **Metadata smuggling.** Restricting client metadata keys to `[a-z0-9-]+` and forbidding the `nak-` prefix prevents clients from spoofing gateway-injected metadata or exploiting case folding.
- **Privacy.** Unencrypted DNS queries and TLS 1.3 SNI reveal the hostname to passive observers. Applications receive client locale, UTC offset, viewport size, and display preferences locally and may transmit them to their origin server.

## IANA Considerations

This specification requests registration of the following entry in the IANA TLS Application-Layer Protocol Negotiation (ALPN) Protocol IDs registry (RFC 7301 section 6).

| Field | Value |
| :--- | :--- |
| Protocol | `nak/1` |
| Identification Sequence | `0x6E 0x61 0x6B 0x2F 0x31` (`"nak/1"`) |
| Reference | `https://github.com/nak-labs/nak/blob/nak-1-protocol-1/docs/nak-1-protocol.md` |

## References

- RFC 2119, Key words for use in RFCs to Indicate Requirement Levels
- RFC 5280, Internet X.509 Public Key Infrastructure Certificate and Certificate Revocation List (CRL) Profile
- RFC 7301, Transport Layer Security (TLS) Application-Layer Protocol Negotiation Extension
- RFC 8032, Edwards-Curve Digital Signature Algorithm (EdDSA)
- RFC 8174, Ambiguity of Uppercase vs Lowercase in RFC 2119 Key Words
- RFC 8446, The Transport Layer Security (TLS) Protocol Version 1.3
- RFC 9000, QUIC, A UDP-Based Multiplexed and Secure Transport
- RFC 9001, Using TLS to Secure QUIC
- [The `nak` URI Scheme](uri-scheme.md)
- [`nakd/README.md`](../nakd/README.md), the `--upstream` backend hop contract
