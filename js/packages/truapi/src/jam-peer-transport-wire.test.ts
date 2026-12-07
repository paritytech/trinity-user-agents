import { expect, test } from "bun:test";
import * as S from "./scale.js";
import * as T from "./generated/types.js";
import {
  JAM_PEER_TRANSPORT_CLOSE,
  JAM_PEER_TRANSPORT_DIAL,
  JAM_PEER_TRANSPORT_EVENTS,
  JAM_PEER_TRANSPORT_LISTEN,
  JAM_PEER_TRANSPORT_OPEN,
  JAM_PEER_TRANSPORT_RECV,
  JAM_PEER_TRANSPORT_RECV_CHUNK,
  JAM_PEER_TRANSPORT_RESET,
  JAM_PEER_TRANSPORT_SEND,
  JAM_PEER_TRANSPORT_SEND_CHUNK,
} from "./generated/wire-table.js";
import { decodeWireMessage, encodeWireMessage } from "./transport.js";

// The same bytes `rust/crates/truapi/tests/jam_peer_transport_contract.rs`
// pins for the Rust SCALE codec: both sides must agree on the frozen V1 layout.
const GENESIS = "0x353963b9cedfe4ea22038081052a5c151b06b55a4a026a97522cd0320cabf49f" as const;
const LOOPBACK_V4_MAPPED = "0x00000000000000000000ffff7f000001" as const;

test("JamPeerTransport is namespace 111 with methods 0..9 in contract order", () => {
  const ids = [JAM_PEER_TRANSPORT_DIAL, JAM_PEER_TRANSPORT_OPEN, JAM_PEER_TRANSPORT_SEND, JAM_PEER_TRANSPORT_RECV,
    JAM_PEER_TRANSPORT_RESET, JAM_PEER_TRANSPORT_CLOSE, JAM_PEER_TRANSPORT_EVENTS,
    JAM_PEER_TRANSPORT_LISTEN, JAM_PEER_TRANSPORT_SEND_CHUNK, JAM_PEER_TRANSPORT_RECV_CHUNK];
  ids.forEach((id, method) => {
    expect(id.trait).toBe(111);
    expect(id.method).toBe(method);
    expect(id.kind).toBe("request");
  });
});

test("JamPeers uses index 7 without changing existing remote permission indices", () => {
  const permission = { tag: "JamPeers", value: { genesis: GENESIS } } as const;
  const encoded = T.RemotePermission.enc(permission);
  expect([...encoded]).toEqual([7, ...S.hexToBytes(GENESIS)]);
  expect(T.RemotePermission.dec(encoded)).toEqual(permission);
  expect([...T.RemotePermission.enc({ tag: "StatementSubmit" })]).toEqual([4]);
  expect([...T.RemotePermission.enc({ tag: "BalanceAccess" })]).toEqual([5]);
});

test("dial request encodes genesis, v4-mapped ip, port, ed25519 and optional p256 as Rust does", () => {
  const encoded = T.VersionedHostJamPeerTransportDialRequest.enc({
    tag: "V1",
    value: { genesis: GENESIS, ip: LOOPBACK_V4_MAPPED, port: 43000, ed25519: `0x${"11".repeat(32)}`, p256: `0x${"02".repeat(33)}` },
  });
  expect([...encoded]).toEqual([
    0,
    ...S.hexToBytes(GENESIS),
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 127, 0, 0, 1,
    0xf8, 0xa7,
    ...new Array<number>(32).fill(0x11),
    1,
    ...new Array<number>(33).fill(0x02),
  ]);
  const withoutP256 = T.VersionedHostJamPeerTransportDialRequest.enc({
    tag: "V1",
    value: { genesis: GENESIS, ip: LOOPBACK_V4_MAPPED, port: 43000, ed25519: `0x${"11".repeat(32)}`, p256: undefined },
  });
  expect(withoutP256.length).toBe(1 + 32 + 16 + 2 + 32 + 1);
  expect(withoutP256[withoutP256.length - 1]).toBe(0);
  expect(T.VersionedHostJamPeerTransportDialRequest.dec(withoutP256)).toEqual({
    tag: "V1",
    value: { genesis: GENESIS, ip: LOOPBACK_V4_MAPPED, port: 43000, ed25519: `0x${"11".repeat(32)}`, p256: undefined },
  });
});

test("send, recv and events payloads match the Rust SCALE bytes", () => {
  expect([...T.VersionedHostJamPeerTransportSendRequest.enc({ tag: "V1", value: { stream: 7, message: "0xaabb", fin: true } })])
    .toEqual([0, 7, 0, 0, 0, 8, 0xaa, 0xbb, 1]);
  expect([...T.VersionedHostJamPeerTransportRecvResponse.enc({ tag: "V1", value: { message: undefined, fin: false, reset: true } })])
    .toEqual([0, 0, 0, 1]);
  expect([...T.VersionedHostJamPeerTransportRecvRequest.enc({ tag: "V1", value: { stream: 3, max: 1 << 20 } })])
    .toEqual([0, 3, 0, 0, 0, 0, 0, 0x10, 0]);
  const events = T.VersionedHostJamPeerTransportEventsResponse.enc({
    tag: "V1",
    value: {
      events: [
        { tag: "ConnClosed", value: { conn: 1 } },
        { tag: "StreamFin", value: { stream: 2 } },
        { tag: "Accepted", value: { conn: 1, stream: 3, kind: 0 } },
      ],
    },
  });
  expect([...events]).toEqual([0, 12, 0, 1, 0, 0, 0, 1, 2, 0, 0, 0, 2, 1, 0, 0, 0, 3, 0, 0, 0, 0]);
  expect([...T.VersionedHostJamPeerTransportEventsRequest.enc({ tag: "V1", value: undefined })]).toEqual([0]);
  expect([...T.VersionedHostJamPeerTransportDialError.enc({ tag: "V1", value: "Unreachable" })]).toEqual([0, 3]);
});

test("listener and accepted-peer payloads retain their field order", () => {
  const ed25519 = `0x${"11".repeat(32)}` as const;
  const listen = { tag: "V1", value: { genesis: GENESIS, ip: LOOPBACK_V4_MAPPED, port: 43000, allowedPeers: [ed25519] } } as const;
  const encoded = T.VersionedHostJamPeerTransportListenRequest.enc({
    ...listen, value: { ...listen.value, allowedPeers: [...listen.value.allowedPeers] },
  });
  expect([...encoded]).toEqual([
    0, ...S.hexToBytes(GENESIS), ...S.hexToBytes(LOOPBACK_V4_MAPPED), 0xf8, 0xa7,
    4, ...S.hexToBytes(ed25519),
  ]);
  expect(T.VersionedHostJamPeerTransportListenRequest.dec(encoded)).toEqual(listen);
  const accepted = { tag: "PeerAccepted", value: { conn: 7, ed25519, ip: LOOPBACK_V4_MAPPED, port: 43000 } } as const;
  const event = T.JamPeerTransportEvent.enc(accepted);
  expect([...event]).toEqual([
    3, 7, 0, 0, 0, ...S.hexToBytes(ed25519), ...S.hexToBytes(LOOPBACK_V4_MAPPED), 0xf8, 0xa7,
  ]);
  expect(T.JamPeerTransportEvent.dec(event)).toEqual(accepted);
});

test("chunk payloads preserve total, offset and empty-message distinction", () => {
  expect([...T.VersionedHostJamPeerTransportSendChunkRequest.enc({
    tag: "V1", value: { stream: 7, total: 3, offset: 1, bytes: "0xaabb", fin: true },
  })]).toEqual([0, 7, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 8, 0xaa, 0xbb, 1]);
  expect([...T.VersionedHostJamPeerTransportRecvChunkRequest.enc({
    tag: "V1", value: { stream: 7, maxBytes: 256 << 10 },
  })]).toEqual([0, 7, 0, 0, 0, 0, 0, 4, 0]);
  const empty = { tag: "V1", value: { total: 0, offset: 0, bytes: "0x", complete: true, fin: false, reset: false } } as const;
  const encoded = T.VersionedHostJamPeerTransportRecvChunkResponse.enc(empty);
  expect([...encoded]).toEqual([0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0]);
  expect(T.VersionedHostJamPeerTransportRecvChunkResponse.dec(encoded)).toEqual(empty);
  expect([...T.VersionedHostJamPeerTransportRecvChunkResponse.enc({
    tag: "V1", value: { total: undefined, offset: 0, bytes: "0x", complete: false, fin: true, reset: false },
  })]).toEqual([0, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
});

test("a NotGranted dial response decodes from a host frame", () => {
  const resultCodec = S.Result(T.VersionedHostJamPeerTransportDialResponse, S.CallError(T.VersionedHostJamPeerTransportDialError));
  const value = resultCodec.enc({ success: false, value: { tag: "Domain", value: { tag: "V1", value: "NotGranted" } } });
  const frame = encodeWireMessage({ requestId: "p", payload: { traitId: 111, methodId: 0, messageType: 1, value } });
  if (frame.isErr()) throw frame.error;
  expect([...frame.value]).toEqual([4, 112, 111, 0, 1, 1, 0, 0, 0]);
  const decoded = decodeWireMessage(frame.value);
  if (decoded.isErr()) throw decoded.error;
  expect(decoded.value.requestId).toBe("p");
  expect(resultCodec.dec(decoded.value.payload.value)).toEqual({
    success: false,
    value: { tag: "Domain", value: { tag: "V1", value: "NotGranted" } },
  });
});
