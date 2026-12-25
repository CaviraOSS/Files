import net from "node:net";
import dgram from "node:dgram";
import os from "node:os";
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { EventEmitter } from "node:events";
import multicastDns from "multicast-dns";
import protobuf from "protobufjs";

const DEVICE_TYPE = 3;
const OS_TYPE = 3;
const DEFAULT_DEVICE_NAME = "NodeJS Peer";
const DEFAULT_DEVICE_TYPE = 3;
const DEFAULT_OS_TYPE = 3;
const DEFAULT_PORT = 45678;
const SERVICE_TYPE = "_FC9F5ED42C8A._tcp.local";
const FILE_CHUNK_SIZE = 512 * 1024;
const MDNS_ADDR = "224.0.0.251";
const MDNS_PORT = 5353;
const DNS_TYPE = { A: 1, PTR: 12, TXT: 16, SRV: 33 };
const D2D_SALT = Buffer.from("82aa55a0d397f88346ca1cee8d3909b95f13fa7deb1d4ab38376b8256da85510", "hex");

const PROTO_SCHEMA = `
syntax = "proto2";
message OfflineFrame {
  enum Version { UNKNOWN_VERSION = 0; V1 = 1; }
  optional Version version = 1;
  optional V1Frame v1 = 2;
}
message V1Frame {
  enum FrameType {
    UNKNOWN_FRAME_TYPE = 0;
    CONNECTION_REQUEST = 1;
    CONNECTION_RESPONSE = 2;
    PAYLOAD_TRANSFER = 3;
    BANDWIDTH_UPGRADE_NEGOTIATION = 4;
    KEEP_ALIVE = 5;
    DISCONNECTION = 6;
    PAIRED_KEY_ENCRYPTION = 7;
    AUTHENTICATION_MESSAGE = 8;
    AUTHENTICATION_RESULT = 9;
    AUTO_RESUME = 10;
    AUTO_RECONNECT = 11;
    BANDWIDTH_UPGRADE_RETRY = 12;
  }
  optional FrameType type = 1;
  optional ConnectionRequestFrame connection_request = 2;
  optional ConnectionResponseFrame connection_response = 3;
  optional PayloadTransferFrame payload_transfer = 4;
  optional KeepAliveFrame keep_alive = 6;
  optional DisconnectionFrame disconnection = 7;
}
message ConnectionRequestFrame {
  optional string endpoint_id = 1;
  optional string endpoint_name = 2;
  optional bytes handshake_data = 3;
  optional bytes endpoint_info = 6;
  optional int32 keep_alive_interval_millis = 8;
  optional int32 keep_alive_timeout_millis = 9;
  optional int32 nonce = 4;
  repeated int32 mediums = 5;
}
message ConnectionResponseFrame {
  enum ResponseStatus {
    UNKNOWN_RESPONSE_STATUS = 0;
    ACCEPT = 1;
    REJECT = 2;
  }
  optional int32 status = 1;
  optional bytes handshake_data = 2;
  optional ResponseStatus response = 3;
  optional OsInfo os_info = 4;
  optional int32 multiplex_socket_bitmask = 5;
  optional int32 nearby_connections_version = 6;
  optional int32 safe_to_disconnect_version = 7;
  optional int32 keep_alive_timeout_millis = 9;
}
message OsInfo {
  enum OsType { UNKNOWN_OS_TYPE = 0; ANDROID = 1; CHROME_OS = 2; WINDOWS = 3; APPLE = 4; }
  optional OsType type = 1;
}
message KeepAliveFrame { optional bool ack = 1; }
message DisconnectionFrame { optional bool request_safe_to_disconnect = 1; optional bool ack_safe_to_disconnect = 2; }
message PayloadTransferFrame {
  enum PacketType { UNKNOWN_PACKET_TYPE = 0; DATA = 1; CONTROL = 2; PAYLOAD_ACK = 3; }
  message PayloadHeader {
    enum PayloadType { UNKNOWN_PAYLOAD_TYPE = 0; BYTES = 1; FILE = 2; STREAM = 3; }
    optional int64 id = 1;
    optional PayloadType type = 2;
    optional int64 total_size = 3;
    optional bool is_sensitive = 4;
    optional string file_name = 5;
    optional string parent_folder = 6;
  }
  message PayloadChunk {
    enum Flags { LAST_CHUNK = 1; }
    optional int32 flags = 1;
    optional int64 offset = 2;
    optional bytes body = 3;
  }
  message ControlMessage {
    enum EventType {
      UNKNOWN_EVENT_TYPE = 0;
      PAYLOAD_ERROR = 1;
      PAYLOAD_CANCELED = 2;
      PAYLOAD_RECEIVED_ACK = 3;
    }
    optional EventType event = 1;
    optional int64 offset = 2;
  }
  optional PacketType packet_type = 1;
  optional PayloadHeader payload_header = 2;
  optional PayloadChunk payload_chunk = 3;
  optional ControlMessage control_message = 4;
}
message Ukey2Message {
  enum Type {
    UNKNOWN_DO_NOT_USE = 0;
    ALERT = 1;
    CLIENT_INIT = 2;
    SERVER_INIT = 3;
    CLIENT_FINISH = 4;
  }
  optional Type message_type = 1;
  optional bytes message_data = 2;
}
message Ukey2ClientInit {
  message CipherCommitment {
    optional int32 handshake_cipher = 1;
    optional bytes commitment = 2;
  }
  optional int32 version = 1;
  optional bytes random = 2;
  repeated CipherCommitment cipher_commitments = 3;
  optional string next_protocol = 4;
}
message Ukey2ServerInit {
  optional int32 version = 1;
  optional bytes random = 2;
  optional int32 handshake_cipher = 3;
  optional bytes public_key = 4;
}
message Ukey2ClientFinished {
  optional bytes public_key = 1;
}
message GenericPublicKey {
  optional int32 type = 1;
  optional EcP256PublicKey ec_p256_public_key = 2;
}
message EcP256PublicKey {
  required bytes x = 1;
  required bytes y = 2;
}
message SecureMessage {
  required bytes header_and_body = 1;
  required bytes signature = 2;
}
message HeaderAndBody {
  required Header header = 1;
  required bytes body = 2;
}
message Header {
  required int32 signature_scheme = 1;
  required int32 encryption_scheme = 2;
  optional bytes verification_key_id = 3;
  optional bytes decryption_key_id = 4;
  optional bytes iv = 5;
  optional bytes public_metadata = 6;
  optional uint32 associated_data_length = 7;
}
message DeviceToDeviceMessage {
  optional bytes message = 1;
  optional int32 sequence_number = 2;
}
message SharingFrame {
  enum Version { UNKNOWN_VERSION = 0; V1 = 1; }
  optional Version version = 1;
  optional SharingV1Frame v1 = 2;
}
message SharingV1Frame {
  enum Type {
    UNKNOWN_FRAME_TYPE = 0;
    INTRODUCTION = 1;
    RESPONSE = 2;
    PAIRED_KEY_ENCRYPTION = 3;
    PAIRED_KEY_RESULT = 4;
    CERTIFICATE_INFO = 5;
    PROGRESS_UPDATE = 6;
    CANCEL = 7;
  }
  optional Type type = 1;
  optional IntroductionFrame introduction = 2;
  optional ConnectionResponseSharing connection_response = 3;
  optional PairedKeyEncryptionFrame paired_key_encryption = 4;
  optional PairedKeyResultFrame paired_key_result = 5;
}
message FileMetadata {
  enum Type { UNKNOWN = 0; IMAGE = 1; VIDEO = 2; APP = 3; AUDIO = 4; DOCUMENT = 5; }
  optional string name = 1;
  optional Type type = 2;
  optional int64 payload_id = 3;
  optional int64 size = 4;
  optional string mime_type = 5;
  optional int64 id = 6;
}
message TextMetadata {
  optional string text_title = 1;
  optional int32 type = 2;
  optional int64 payload_id = 3;
  optional int64 size = 4;
}
message IntroductionFrame {
  repeated FileMetadata file_metadata = 1;
  repeated TextMetadata text_metadata = 2;
  optional string required_package = 3;
}
message ConnectionResponseSharing {
  enum Status {
    UNKNOWN = 0;
    ACCEPT = 1;
    REJECT = 2;
    NOT_ENOUGH_SPACE = 3;
    UNSUPPORTED_ATTACHMENT_TYPE = 4;
    TIMED_OUT = 5;
  }
  optional Status status = 1;
}
message PairedKeyEncryptionFrame {
  optional bytes signed_data = 1;
  optional bytes secret_id_hash = 2;
  optional bytes optional_signed_data = 3;
}
message PairedKeyResultFrame {
  enum Status { UNKNOWN = 0; SUCCESS = 1; FAIL = 2; UNABLE = 3; }
  optional Status status = 1;
  optional int32 os_type = 2;
}
`;

const root = protobuf.parse(PROTO_SCHEMA, { keepCase: true }).root;
const OfflineFrame = root.lookupType("OfflineFrame");
const Ukey2Message = root.lookupType("Ukey2Message");
const Ukey2ClientInit = root.lookupType("Ukey2ClientInit");
const Ukey2ServerInit = root.lookupType("Ukey2ServerInit");
const Ukey2ClientFinished = root.lookupType("Ukey2ClientFinished");
const GenericPublicKey = root.lookupType("GenericPublicKey");
const SecureMessage = root.lookupType("SecureMessage");
const HeaderAndBody = root.lookupType("HeaderAndBody");
const DeviceToDeviceMessage = root.lookupType("DeviceToDeviceMessage");
const SharingFrame = root.lookupType("SharingFrame");
const SharingV1Frame = root.lookupType("SharingV1Frame");

function encodeLengthPrefixed(buf) {
  const out = Buffer.allocUnsafe(4 + buf.length);
  out.writeUInt32BE(buf.length, 0);
  buf.copy(out, 4);
  return out;
}

function hkdfSha256(ikm, salt, info, len) {
  const prk = crypto.createHmac("sha256", salt).update(ikm).digest();
  let prev = Buffer.alloc(0);
  let out = Buffer.alloc(0);
  let counter = 1;
  while (out.length < len) {
    prev = crypto.createHmac("sha256", prk).update(Buffer.concat([prev, info, Buffer.from([counter++])])).digest();
    out = Buffer.concat([out, prev]);
  }
  return out.subarray(0, len);
}

function toJavaBigIntBytes(buf) {
  let idx = 0;
  while (idx < buf.length - 1 && buf[idx] === 0) idx++;
  const slice = buf.subarray(idx);
  return slice[0] & 0x80 ? Buffer.concat([Buffer.from([0]), slice]) : Buffer.from(slice);
}

function fromTwosComplement(buf) {
  const raw = buf[0] === 0 ? buf.subarray(1) : buf;
  if (raw.length === 32) return Buffer.from(raw);
  const out = Buffer.alloc(32);
  raw.copy(out, 32 - raw.length);
  return out;
}

function derivePin(auth) {
  let hash = 0;
  let mult = 1;
  const bytes = new Int8Array(auth.buffer, auth.byteOffset, auth.byteLength);
  for (let i = 0; i < bytes.length; i++) {
    hash = (hash + bytes[i] * mult) % 9973;
    mult = (mult * 31) % 9973;
  }
  return String(Math.abs(hash)).padStart(4, "0");
}

function parsePeerName(req) {
  const info = req?.endpoint_info?.length > 18 ? req.endpoint_info : req?.handshake_data;
  if (info && info.length > 18) {
    const nameLen = info[17];
    if (nameLen > 0 && 18 + nameLen <= info.length) {
      return Buffer.from(info.subarray(18, 18 + nameLen)).toString("utf8");
    }
  }

  const raw = String(req?.endpoint_name || "");
  const match = raw.match(/[\x20-\x7e]+$/);
  return match?.[0]?.trim() || "Nearby device";
}

function numberValue(value) {
  const number = typeof value?.toNumber === "function" ? value.toNumber() : Number(value ?? 0);
  return Number.isFinite(number) ? number : 0;
}

function getUniqueOutputPath(directory, rawName, reservedNames) {
  const normalizedName = String(rawName || "shared_file")
    .replace(/\\/g, "/")
    .split("/")
    .pop()
    .replace(/[\u0000-\u001f<>:"|?*]/g, "_")
    .trim();
  const safeName = normalizedName && normalizedName !== "." && normalizedName !== ".." ? normalizedName : "shared_file";
  const extension = path.extname(safeName);
  const basename = path.basename(safeName, extension);

  for (let index = 0; index < 10000; index++) {
    const candidate = index === 0 ? safeName : `${basename} (${index})${extension}`;
    const outputPath = path.resolve(directory, candidate);
    if (path.dirname(outputPath) !== path.resolve(directory)) continue;
    if (!reservedNames.has(candidate.toLowerCase()) && !fs.existsSync(outputPath)) {
      reservedNames.add(candidate.toLowerCase());
      return outputPath;
    }
  }
  throw new Error("Unable to choose a unique file name for the received item");
}

// ---------------------------------------------------------------------------
// 3. Per-Connection Quick Share Session State Machine
// ---------------------------------------------------------------------------
class QuickShareSession {
  constructor(socket, options = {}) {
    this.socket = socket;
    this.id = options.id;
    this.downloadDir = options.downloadDir;
    this.callbacks = options.callbacks || {};
    this.rxBuffer = Buffer.alloc(0);
    this.state = "WAIT_CONN_REQ";
    this.peerName = "Nearby device";
    this.pin = null;
    this.pendingIntroduction = null;
    this.approvalTimer = null;
    this.completed = false;
    this.savedFiles = [];
    this.reservedNames = new Set();
    this.clientInitRaw = null;
    this.serverInitRaw = null;
    this.clientCommitment = null;
    this.ecdh = crypto.createECDH("prime256v1");
    this.ecdh.generateKeys();

    this.decryptKey = null;
    this.recvHmacKey = null;
    this.encryptKey = null;
    this.sendHmacKey = null;
    this.sendSeq = 0;
    this.recvSeq = 0;

    this.incomingFiles = new Map();
    this.incomingTextPayloads = new Map();
    this.incomingBytesPayloads = new Map();
    this.expectedAttachmentCount = 0;
    this.completedAttachmentCount = 0;
  }

  handleClose() {
    clearTimeout(this.approvalTimer);
    this.approvalTimer = null;
    for (const file of this.incomingFiles.values()) {
      file.writeStream.destroy();
      fs.promises.rm(file.outPath, { force: true }).catch(() => { });
    }
    this.incomingFiles.clear();
    this.callbacks.onClose?.(this.id);
  }

  resolveRequest(accepted) {
    if (!this.pendingIntroduction || this.state !== "WAITING_FOR_APPROVAL") return false;
    clearTimeout(this.approvalTimer);
    this.approvalTimer = null;

    if (!accepted) {
      this.sendEncryptedBytesPayload({
        type: 2,
        connection_response: { status: 2 }, // REJECT
      });
      this.state = "DECLINED";
      this.callbacks.onDeclined?.(this.id);
      this.sendDisconnection({ requestSafe: true });
      this.socket.end();
      this.pendingIntroduction = null;
      return true;
    }

    try {
      fs.mkdirSync(this.downloadDir, { recursive: true });
      const { files, texts } = this.pendingIntroduction;
      for (const file of files) {
        const outputPath = getUniqueOutputPath(this.downloadDir, file.name, this.reservedNames);
        const writeStream = fs.createWriteStream(outputPath, { flags: "wx" });
        writeStream.on("error", (error) => {
          this.callbacks.onError?.(this.id, error);
          this.socket.destroy();
        });
        this.incomingFiles.set(file.payloadId, {
          ...file,
          outPath: outputPath,
          writeStream,
          receivedBytes: 0,
        });
      }
      for (const text of texts) {
        const outputPath = getUniqueOutputPath(this.downloadDir, `${text.title || "Shared text"}.txt`, this.reservedNames);
        this.incomingTextPayloads.set(text.payloadId, { ...text, outPath: outputPath });
      }

      this.expectedAttachmentCount = files.length + texts.length;
      this.state = "TRANSFERRING";
      this.pendingIntroduction = null;
      this.callbacks.onAccepted?.(this.id, this.expectedAttachmentCount);
      this.sendEncryptedBytesPayload({
        type: 2,
        connection_response: { status: 1 }, // ACCEPT
      });
      this.checkTransferComplete();
      return true;
    } catch (error) {
      this.callbacks.onError?.(this.id, error);
      this.socket.destroy();
      return false;
    }
  }

  sendRawFrame(buf) {
    // console.log(`  [TX ${buf.length}B] ${buf.subarray(0, 32).toString("hex")}...`);
    this.socket.write(encodeLengthPrefixed(buf));
  }

  sendOfflineFrame(v1Obj) {
    const msg = OfflineFrame.create({ version: 1, v1: v1Obj });
    this.sendRawFrame(Buffer.from(OfflineFrame.encode(msg).finish()));
  }

  sendEncryptedOfflineFrame(v1Obj) {
    const offlineMsg = OfflineFrame.create({
      version: 1,
      v1: v1Obj,
    });
    const plainOfflineBytes = Buffer.from(OfflineFrame.encode(offlineMsg).finish());

    this.sendSeq += 1;
    const d2dMsg = DeviceToDeviceMessage.create({
      message: plainOfflineBytes,
      sequence_number: this.sendSeq,
    });
    const d2dBytes = Buffer.from(DeviceToDeviceMessage.encode(d2dMsg).finish());

    const iv = crypto.randomBytes(16);
    const cipher = crypto.createCipheriv("aes-256-cbc", this.encryptKey, iv);
    const encryptedBody = Buffer.concat([cipher.update(d2dBytes), cipher.final()]);

    const headerAndBody = HeaderAndBody.create({
      header: {
        signature_scheme: 1, // HMAC_SHA256
        encryption_scheme: 2, // AES_256_CBC
        iv,
        public_metadata: Buffer.from([0x08, 0x0d, 0x10, 0x01]),
      },
      body: encryptedBody,
    });
    const habBytes = Buffer.from(HeaderAndBody.encode(headerAndBody).finish());
    const signature = crypto.createHmac("sha256", this.sendHmacKey).update(habBytes).digest();

    const secMsg = SecureMessage.create({
      header_and_body: habBytes,
      signature,
    });
    this.sendRawFrame(Buffer.from(SecureMessage.encode(secMsg).finish()));
  }

  sendEncryptedPayloadTransfer(payloadTransferObj) {
    this.sendEncryptedOfflineFrame({ type: 3, payload_transfer: payloadTransferObj });
  }

  sendPayloadReceivedAck(payloadId, payloadType, offset) {
    this.sendEncryptedPayloadTransfer({
      packet_type: 2, // CONTROL
      payload_header: {
        id: payloadId.toString(),
        type: payloadType,
      },
      control_message: {
        event: 3, // PAYLOAD_RECEIVED_ACK
        offset: offset.toString(),
      },
    });
  }

  /**
   * Two-frame BYTES payload shape required by Nearby Connections / Quick Share:
   * 1. Data chunk with flags = 0
   * 2. Dedicated empty LAST_CHUNK terminator with flags = 1 at offset = totalSize
   */
  sendEncryptedBytesPayload(sharingFrameObj) {
    const sharingBytes = Buffer.from(
      SharingFrame.encode(
        SharingFrame.create({
          version: 1,
          v1: SharingV1Frame.create(sharingFrameObj),
        })
      ).finish()
    );
    const randBuf = crypto.randomBytes(8);
    randBuf[0] &= 0x7f;
    const payloadId = randBuf.readBigInt64BE(0).toString();

    const payloadHeader = {
      id: payloadId,
      type: 1, // BYTES
      total_size: sharingBytes.length,
      is_sensitive: false,
    };

    // Frame 1: data chunk (flags = 0)
    this.sendEncryptedPayloadTransfer({
      packet_type: 1, // DATA
      payload_header: payloadHeader,
      payload_chunk: {
        flags: 0,
        offset: 0,
        body: sharingBytes,
      },
    });

    // Frame 2: empty LAST_CHUNK terminator (flags = 1)
    this.sendEncryptedPayloadTransfer({
      packet_type: 1, // DATA
      payload_header: payloadHeader,
      payload_chunk: {
        flags: 1, // LAST_CHUNK
        offset: sharingBytes.length,
        body: Buffer.alloc(0),
      },
    });
  }

  sendDisconnection({ requestSafe = false, ackSafe = false } = {}) {
    this.sendEncryptedOfflineFrame({
      type: 6, // DISCONNECTION
      disconnection: {
        request_safe_to_disconnect: requestSafe,
        ack_safe_to_disconnect: ackSafe,
      },
    });
  }

  checkTransferComplete() {
    if (
      this.expectedAttachmentCount > 0 &&
      this.completedAttachmentCount >= this.expectedAttachmentCount &&
      this.incomingFiles.size === 0 &&
      this.incomingTextPayloads.size === 0 &&
      !this.completed
    ) {
      this.completed = true;
      this.sendDisconnection({ requestSafe: true });
      this.callbacks.onComplete?.(this.id, this.savedFiles);
    }
  }

  onData(chunk) {
    this.rxBuffer = Buffer.concat([this.rxBuffer, chunk]);

    while (this.rxBuffer.length >= 4) {
      const frameLen = this.rxBuffer.readUInt32BE(0);
      if (frameLen > 10 * 1024 * 1024) {
        console.error(`[ERROR] Invalid frame length: ${frameLen}`);
        this.socket.destroy();
        return;
      }
      if (this.rxBuffer.length < 4 + frameLen) break;

      const frameBytes = this.rxBuffer.subarray(4, 4 + frameLen);
      this.rxBuffer = this.rxBuffer.subarray(4 + frameLen);
      /* console.log(
        `  [RX ${frameBytes.length}B | state=${this.state}] ${frameBytes.subarray(0, 32).toString("hex")}...`
      ); */
      this.handleFrame(frameBytes);
    }
  }

  handleFrame(frameBytes) {
    try {
      const isEncrypted =
        this.state === "ENCRYPTED" ||
        this.state === "WAITING_FOR_APPROVAL" ||
        this.state === "TRANSFERRING";
      // Unencrypted OfflineFrame (field 1 = 0x08, version 1 = 0x01)
      if (
        !isEncrypted &&
        frameBytes.length >= 2 &&
        frameBytes[0] === 0x08 &&
        frameBytes[1] === 0x01
      ) {
        const offline = OfflineFrame.decode(frameBytes);
        if (offline.v1?.type === 1) {
          const req = offline.v1.connection_request;
          //this.peerName = String(req?.endpoint_name || "Nearby device").slice(0, 128);
          this.peerName = parsePeerName(req);
          // console.log(`[1/4] CONNECTION_REQUEST from "${this.peerName}" (${req?.endpoint_id})`);

          this.state = "WAIT_CLIENT_INIT";
          return;
        }
        if (offline.v1?.type === 2) {
          if (this.state === "WAIT_PEER_CONNECTION_RESPONSE") {
            /* console.log(
             `[INFO] Peer confirmed CONNECTION_RESPONSE (response=${offline.v1.connection_response?.response})`
           ); */
            this.state = "ENCRYPTED";
            this.sendEncryptedBytesPayload({
              type: 3, // PAIRED_KEY_ENCRYPTION
              paired_key_encryption: {
                secret_id_hash: crypto.randomBytes(6),
                signed_data: crypto.randomBytes(72),
              },
            });
          } else {
            /* console.log(
              `[INFO] Peer sent CONNECTION_RESPONSE (status=${offline.v1.connection_response?.response})`
            ); */
          }
          return;
        }
      }

      if (this.state === "WAIT_CLIENT_INIT") {
        this.clientInitRaw = frameBytes;
        const ukeyMsg = Ukey2Message.decode(frameBytes);
        if (ukeyMsg.message_type !== 2) {
          throw new Error(`Expected CLIENT_INIT (2), got ${ukeyMsg.message_type}`);
        }
        const clientInit = Ukey2ClientInit.decode(ukeyMsg.message_data);
        // console.log(
        //  `[2/4] UKEY2 CLIENT_INIT (version=${clientInit.version}, next_protocol=${clientInit.next_protocol})`
        //);
        this.clientCommitment = clientInit.cipher_commitments?.find(
          (commitment) => commitment.handshake_cipher === 100
        )?.commitment;
        if (!this.clientCommitment) {
          throw new Error("Client did not offer the P256_SHA512 handshake cipher");
        }

        const pubUncompressed = this.ecdh.getPublicKey(); // 0x04 || X(32) || Y(32)
        const x = toJavaBigIntBytes(pubUncompressed.subarray(1, 33));
        const y = toJavaBigIntBytes(pubUncompressed.subarray(33, 65));

        const genPub = GenericPublicKey.create({
          type: 1, // EC_P256
          ec_p256_public_key: { x, y },
        });

        const serverInit = Ukey2ServerInit.create({
          version: 1,
          random: crypto.randomBytes(32),
          handshake_cipher: 100, // P256_SHA512
          public_key: GenericPublicKey.encode(genPub).finish(),
        });

        const serverUkeyMsg = Ukey2Message.create({
          message_type: 3, // SERVER_INIT
          message_data: Ukey2ServerInit.encode(serverInit).finish(),
        });

        this.serverInitRaw = Buffer.from(Ukey2Message.encode(serverUkeyMsg).finish());
        this.sendRawFrame(this.serverInitRaw);
        // console.log(`[2/4] Sent UKEY2 SERVER_INIT`);
        this.state = "WAIT_CLIENT_FINISH";
        return;
      }

      if (this.state === "WAIT_CLIENT_FINISH") {
        const ukeyMsg = Ukey2Message.decode(frameBytes);
        if (ukeyMsg.message_type === 1) {
          throw new Error(`UKEY2 ALERT from peer: ${ukeyMsg.message_data?.toString("hex")}`);
        }
        if (ukeyMsg.message_type !== 4) {
          throw new Error(`Expected CLIENT_FINISH (4), got ${ukeyMsg.message_type}`);
        }

        const clientFinish = Ukey2ClientFinished.decode(ukeyMsg.message_data);
        const clientFinishHash = crypto.createHash("sha512").update(frameBytes).digest();
        if (
          this.clientCommitment.length !== clientFinishHash.length ||
          !crypto.timingSafeEqual(this.clientCommitment, clientFinishHash)
        ) {
          throw new Error("UKEY2 CLIENT_FINISH commitment verification failed");
        }
        const peerGenKey = GenericPublicKey.decode(clientFinish.public_key);

        const peerX = fromTwosComplement(peerGenKey.ec_p256_public_key.x);
        const peerY = fromTwosComplement(peerGenKey.ec_p256_public_key.y);
        const peerUncompressed = Buffer.concat([Buffer.from([0x04]), peerX, peerY]);

        const rawSecret = this.ecdh.computeSecret(peerUncompressed);
        const dhs = crypto.createHash("sha256").update(rawSecret).digest();

        const handshakeTranscript = Buffer.concat([this.clientInitRaw, this.serverInitRaw]);
        const nextSecret = hkdfSha256(dhs, Buffer.from("UKEY2 v1 next"), handshakeTranscript, 32);

        const authString = hkdfSha256(dhs, Buffer.from("UKEY2 v1 auth"), handshakeTranscript, 32);
        this.pin = derivePin(authString);

        const clientD2dKey = hkdfSha256(nextSecret, D2D_SALT, Buffer.from("client"), 32);
        const serverD2dKey = hkdfSha256(nextSecret, D2D_SALT, Buffer.from("server"), 32);
        const keychainSalt = crypto.createHash("sha256").update("SecureMessage").digest();

        this.decryptKey = hkdfSha256(clientD2dKey, keychainSalt, Buffer.from("ENC:2"), 32);
        this.recvHmacKey = hkdfSha256(clientD2dKey, keychainSalt, Buffer.from("SIG:1"), 32);
        this.encryptKey = hkdfSha256(serverD2dKey, keychainSalt, Buffer.from("ENC:2"), 32);
        this.sendHmacKey = hkdfSha256(serverD2dKey, keychainSalt, Buffer.from("SIG:1"), 32);

        // Send our ConnectionResponse{ACCEPT} first, then await peer's
        this.sendOfflineFrame({
          type: 2,
          connection_response: {
            status: 0,
            response: 1, // ACCEPT
            os_info: { type: OS_TYPE },
            multiplex_socket_bitmask: 0,
            nearby_connections_version: 1,
            safe_to_disconnect_version: 1,
            keep_alive_timeout_millis: 5000,
          },
        });
        // console.log(`[3/4] Sent CONNECTION_RESPONSE (ACCEPT), awaiting peer's...`);
        this.state = "WAIT_PEER_CONNECTION_RESPONSE";
        return;
      }

      if (isEncrypted) {
        const secMsg = SecureMessage.decode(frameBytes);
        if (!secMsg.signature || secMsg.signature.length !== 32) {
          throw new Error("Invalid SecureMessage signature length");
        }
        const expectedSignature = crypto
          .createHmac("sha256", this.recvHmacKey)
          .update(secMsg.header_and_body)
          .digest();
        if (!crypto.timingSafeEqual(secMsg.signature, expectedSignature)) {
          throw new Error("SecureMessage HMAC verification failed");
        }

        const hab = HeaderAndBody.decode(secMsg.header_and_body);
        const decipher = crypto.createDecipheriv("aes-256-cbc", this.decryptKey, hab.header.iv);
        const d2dBytes = Buffer.concat([decipher.update(hab.body), decipher.final()]);
        const d2dMsg = DeviceToDeviceMessage.decode(d2dBytes);

        // Enforce strict pre-incremented sequence number monotonicity
        this.recvSeq += 1;
        if (d2dMsg.sequence_number !== this.recvSeq) {
          throw new Error(
            `Sequence number mismatch: expected ${this.recvSeq}, got ${d2dMsg.sequence_number}`
          );
        }

        const offlineFrame = OfflineFrame.decode(d2dMsg.message);
        const v1 = offlineFrame.v1;
        // console.log(`[4/4] Decrypted OfflineFrame type=${v1?.type}`);

        if (v1?.type === 5) {
          this.sendEncryptedOfflineFrame({ type: 5, keep_alive: { ack: true } });
          return;
        }

        if (v1?.type === 6) {
          // console.log("[INFO] Peer sent DISCONNECTION");
          if (v1.disconnection?.request_safe_to_disconnect) {
            this.sendDisconnection({ ackSafe: true });
          }
          this.socket.end();
          return;
        }

        if (v1?.type === 3 && v1.payload_transfer) {
          this.handlePayloadTransfer(v1.payload_transfer);
        }
      }
    } catch (err) {
      console.error("[FRAME ERROR]", err.message);
      this.callbacks.onError?.(this.id, err);
      this.socket.destroy();
    }
  }

  handlePayloadTransfer(pt) {
    const header = pt.payload_header;
    const chunk = pt.payload_chunk;
    if (!header || !chunk) {
      // console.log(
      //  `[PAYLOAD CONTROL] packet=${pt.packet_type} event=${pt.control_message?.event} id=${header?.id} offset=${pt.control_message?.offset}`
      //);
      return;
    }

    const payloadId = header.id.toString();
    // console.log(
    //  `[PAYLOAD] packet=${pt.packet_type} id=${payloadId} type=${header.type} total=${header.total_size} flags=${chunk.flags} bytes=${chunk.body?.length ?? 0}`
    //);

    if (pt.packet_type !== 1) {
      return;
    }

    if (header.type === 1) {
      const payload = this.incomingBytesPayloads.get(payloadId) || {
        chunks: [],
        receivedBytes: 0,
      };
      if (chunk.body?.length) {
        payload.chunks.push(chunk.body);
        payload.receivedBytes += chunk.body.length;
      }
      if ((chunk.flags & 1) !== 1) {
        this.incomingBytesPayloads.set(payloadId, payload);
        return;
      }

      this.incomingBytesPayloads.delete(payloadId);
      const totalSize =
        typeof header.total_size?.toNumber === "function"
          ? header.total_size.toNumber()
          : Number(header.total_size ?? payload.receivedBytes);
      if (payload.receivedBytes !== totalSize) {
        console.error(
          `[PAYLOAD SIZE MISMATCH] id=${payloadId} expected=${totalSize} received=${payload.receivedBytes}`
        );
        return;
      }

      this.sendPayloadReceivedAck(payloadId, header.type, payload.receivedBytes);
      if (payload.receivedBytes === 0) return;

      const fullBytes = Buffer.concat(payload.chunks, payload.receivedBytes);

      // Check if this BYTES payload is a shared text/URL attachment from INTRODUCTION
      if (this.incomingTextPayloads.has(payloadId)) {
        const meta = this.incomingTextPayloads.get(payloadId);
        this.incomingTextPayloads.delete(payloadId);
        fs.promises.writeFile(meta.outPath, fullBytes, { flag: "wx" })
          .then(() => {
            const savedFile = { name: path.basename(meta.outPath), path: meta.outPath, size: fullBytes.length, kind: "text" };
            this.savedFiles.push(savedFile);
            this.callbacks.onFileComplete?.(this.id, savedFile);
            this.completedAttachmentCount += 1;
            this.callbacks.onProgress?.(this.id, {
              name: path.basename(meta.outPath),
              receivedBytes: fullBytes.length,
              totalBytes: fullBytes.length,
            });
            this.checkTransferComplete();
          })
          .catch((error) => {
            this.callbacks.onError?.(this.id, error);
            this.socket.destroy();
          });
        return;
      }

      const sharingFrame = SharingFrame.decode(fullBytes);
      const sharingV1 = sharingFrame.v1;
      // console.log(`[SHARING FRAME] type=${sharingV1?.type}`);

      if (sharingV1?.type === 3) {
        this.sendEncryptedBytesPayload({
          type: 4, // PAIRED_KEY_RESULT
          paired_key_result: { status: 3, os_type: OS_TYPE }, // UNABLE
        });
      } else if (sharingV1?.type === 4) {
        // console.log(
        //  `[PAIRED KEY RESULT] peer status=${sharingV1.paired_key_result?.status} os_type=${sharingV1.paired_key_result?.os_type}`
        // );
      } else if (sharingV1?.type === 1 && sharingV1.introduction) {
        if (this.state === "WAITING_FOR_APPROVAL" || this.state === "TRANSFERRING") return;
        const files = (sharingV1.introduction.file_metadata || [])
          .filter((file) => file.payload_id != null)
          .map((file) => ({
            payloadId: file.payload_id.toString(),
            name: String(file.name || `file_${file.payload_id}`).slice(0, 512),
            type: file.type ?? 0,
            mimeType: String(file.mime_type || "").slice(0, 128),
            size: numberValue(file.size),
          }));
        const texts = (sharingV1.introduction.text_metadata || [])
          .filter((text) => text.payload_id != null)
          .map((text) => ({
            payloadId: text.payload_id.toString(),
            title: String(text.text_title || "Shared text").slice(0, 512),
            size: numberValue(text.size),
          }));
        if (!files.length && !texts.length) {
          this.sendEncryptedBytesPayload({
            type: 2,
            connection_response: { status: 4 }, // UNSUPPORTED_ATTACHMENT_TYPE
          });
          this.socket.end();
          return;
        }

        this.pendingIntroduction = { files, texts };
        this.state = "WAITING_FOR_APPROVAL";
        const request = {
          id: this.id,
          pin: this.pin,
          sender: this.peerName,
          files: files.map(({ payloadId, ...file }) => ({ ...file, payloadId })),
          texts: texts.map(({ payloadId, ...text }) => ({ ...text, payloadId })),
          totalBytes: [...files, ...texts].reduce((total, item) => total + item.size, 0),
        };
        this.approvalTimer = setTimeout(() => this.resolveRequest(false), 60000);
        this.approvalTimer.unref?.();
        this.callbacks.onRequest?.(request);
      } else {
        // console.log(`[INFO] Ignoring unsupported SharingFrame type=${sharingV1?.type}`);
      }
      return;
    }

    if (header.type === 2) {
      const fileEntry = this.incomingFiles.get(payloadId);
      if (!fileEntry) {
        console.warn(`[UNMATCHED FILE PAYLOAD] id=${payloadId} size=${header.total_size}`);
        return;
      }

      if (chunk.body?.length) {
        if (fileEntry.size > 0 && fileEntry.receivedBytes + chunk.body.length > fileEntry.size) {
          this.callbacks.onError?.(this.id, new Error(`Received more data than expected for ${fileEntry.name}`));
          this.socket.destroy();
          return;
        }
        fileEntry.writeStream.write(chunk.body);
        fileEntry.receivedBytes += chunk.body.length;
        this.callbacks.onProgress?.(this.id, {
          name: fileEntry.name,
          receivedBytes: fileEntry.receivedBytes,
          totalBytes: fileEntry.size,
        });
      }

      if ((chunk.flags & 1) === 1) {
        this.incomingFiles.delete(payloadId);
        fileEntry.writeStream.end(() => {
          if (fileEntry.size > 0 && fileEntry.receivedBytes !== fileEntry.size) {
            this.callbacks.onError?.(this.id, new Error(`Received an incomplete file: ${fileEntry.name}`));
            this.socket.destroy();
            return;
          }
          const savedFile = {
            name: path.basename(fileEntry.outPath),
            path: fileEntry.outPath,
            size: fileEntry.receivedBytes,
            kind: "file",
          };
          this.savedFiles.push(savedFile);
          this.callbacks.onFileComplete?.(this.id, savedFile);
          this.sendPayloadReceivedAck(payloadId, header.type, fileEntry.receivedBytes);
          this.completedAttachmentCount += 1;
          this.checkTransferComplete();
        });
      }
      return;
    }

    // console.log(`[INFO] Ignoring payload type=${header.type} id=${payloadId}`);
  }
}

// ---------------------------------------------------------------------------
// 4. mDNS Advertising + TCP Server Bootstrap
// ---------------------------------------------------------------------------
function getLocalIPv4() { return getLocalIPv4s()[0] || "127.0.0.1"; }

function toBase64Url(buf) {
  return buf.toString("base64").replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function buildQuickShareRecords(deviceName, deviceType) {
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
  const endpointId = Array.from(crypto.randomBytes(4))
    .map((b) => chars[b % chars.length])
    .join("");
  const instanceName = toBase64Url(
    Buffer.concat([
      Buffer.from([0x23]),
      Buffer.from(endpointId, "ascii"),
      Buffer.from([0xfc, 0x9f, 0x5e, 0x00, 0x00]),
    ])
  );
  const nameBuf = Buffer.from(deviceName, "utf8");
  const txtN = toBase64Url(
    Buffer.concat([
      Buffer.from([(deviceType & 0x07) << 1]),
      crypto.randomBytes(16),
      Buffer.from([nameBuf.length]),
      nameBuf,
    ])
  );
  return { endpointId, instanceName, txtN };
}

export class QuickShareReceiver {
  constructor({ deviceName = "Quickshare", port = DEFAULT_PORT, downloadDir, onEvent = () => { } } = {}) {
    this.deviceName = deviceName;
    this.port = port;
    this.downloadDir = path.resolve(downloadDir || path.join(os.homedir(), "Downloads", "Quickshare"));
    this.onEvent = onEvent;
    this.server = null;
    this.mdns = null;
    this.timer = null;
    this.sessions = new Map();
    this.address = null;
    this.fullServiceName = null;
  }

  publish(event) {
    this.onEvent(event);
  }

  async start() {
    if (this.server) return this.address;
    await fs.promises.mkdir(this.downloadDir, { recursive: true });

    this.server = net.createServer((socket) => {
      socket.setNoDelay(true);
      const id = crypto.randomUUID();
      const callbacks = {
        onRequest: (request) => this.publish({ type: "request", request }),
        onAccepted: (requestId, totalItems) => this.publish({ type: "accepted", id: requestId, totalItems }),
        onProgress: (requestId, progress) => this.publish({ type: "progress", id: requestId, ...progress }),
        onFileComplete: (requestId, file) => this.publish({ type: "file", id: requestId, file }),
        onComplete: (requestId, files) => this.publish({ type: "complete", id: requestId, files }),
        onDeclined: (requestId) => this.publish({ type: "declined", id: requestId }),
        onError: (requestId, error) => this.publish({ type: "error", id: requestId, message: error.message }),
        onClose: (requestId) => {
          this.sessions.delete(requestId);
          this.publish({ type: "disconnected", id: requestId });
        },
      };
      const session = new QuickShareSession(socket, {
        id,
        downloadDir: this.downloadDir,
        callbacks,
      });
      this.sessions.set(id, session);
      socket.on("data", (chunk) => session.onData(chunk));
      socket.on("error", (error) => this.publish({ type: "error", id, message: error.message }));
      socket.on("close", () => session.handleClose());
    });

    await new Promise((resolve, reject) => {
      const onError = (error) => {
        this.server.removeListener("listening", onListening);
        reject(error);
      };
      const onListening = () => {
        this.server.removeListener("error", onError);
        this.server.on("error", (error) => this.publish({ type: "error", message: error.message }));
        resolve();
      };
      this.server.once("error", onError);
      this.server.once("listening", onListening);
      this.server.listen(this.port, "0.0.0.0");
    });

    const localIp = getLocalIPv4();
    if (!localIp) {
      await this.stop();
      throw new Error("No non-loopback IPv4 network is available for Quick Share");
    }

    const boundPort = this.server.address().port;
    const hostname = `${os.hostname().replace(/\.local$/, "")}.local`;
    const { instanceName, txtN } = buildQuickShareRecords(this.deviceName, DEVICE_TYPE);
    this.fullServiceName = `${instanceName}.${SERVICE_TYPE}`;
    this.address = { ip: localIp, port: boundPort };

    this.mdns = multicastDns({ interface: localIp });
    const advertise = () => {
      this.mdns?.respond([
        { name: SERVICE_TYPE, type: "PTR", ttl: 120, data: this.fullServiceName },
        {
          name: this.fullServiceName,
          type: "SRV",
          ttl: 120,
          data: { port: boundPort, weight: 0, priority: 0, target: hostname },
        },
        { name: this.fullServiceName, type: "TXT", ttl: 120, data: [`n=${txtN}`] },
        { name: hostname, type: "A", ttl: 120, data: localIp },
      ]);
    };

    this.mdns.on("query", (query) => {
      if (query.questions.some((question) => question.name.toLowerCase().includes("fc9f5ed42c8a"))) advertise();
    });
    this.mdns.on("error", (error) => this.publish({ type: "error", message: error.message }));
    this.mdns.on("warning", (error) => this.publish({ type: "error", message: error.message }));
    advertise();
    this.timer = setInterval(advertise, 2000);
    this.timer.unref?.();

    this.publish({ type: "service", running: true, ...this.address, downloadDir: this.downloadDir });
    return this.address;
  }

  resolveRequest(id, accepted) {
    const session = this.sessions.get(id);
    if (!session) return false;
    return session.resolveRequest(accepted);
  }

  async stop() {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;

    if (this.mdns) {
      try {
        if (this.fullServiceName) {
          this.mdns.respond([{ name: SERVICE_TYPE, type: "PTR", ttl: 0, data: this.fullServiceName }]);
        }
        await new Promise((resolve) => this.mdns.destroy(resolve));
      } catch {
        this.mdns.destroy();
      }
      this.mdns = null;
    }

    for (const [id, session] of this.sessions) {
      if (session.state === "WAITING_FOR_APPROVAL") session.resolveRequest(false);
      else session.socket.destroy();
      this.sessions.delete(id);
    }

    if (this.server) {
      const server = this.server;
      this.server = null;
      if (server.listening) {
        await new Promise((resolve, reject) => {
          server.close((error) => (error ? reject(error) : resolve()));
        });
      }
    }
    this.address = null;
    this.fullServiceName = null;
    this.publish({ type: "service", running: false });
  }
}

function randomPositiveInt64() {
  const randBuf = crypto.randomBytes(8);
  randBuf[0] &= 0x7f;
  const val = randBuf.readBigInt64BE(0);
  return (val === 0n ? 1n : val).toString();
}

function randomEndpointId() {
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
  return Array.from(crypto.randomBytes(4))
    .map((b) => chars[b % chars.length])
    .join("");
}

function buildEndpointInfo(deviceName, deviceType) {
  const nameBuf = Buffer.from(deviceName, "utf8");
  return Buffer.concat([
    Buffer.from([(deviceType & 0x07) << 1]),
    crypto.randomBytes(16),
    Buffer.from([nameBuf.length]),
    nameBuf,
  ]);
}

function parseTxtN(txtValue) {
  const b64 = txtValue.replace(/-/g, "+").replace(/_/g, "/");
  const buf = Buffer.from(b64, "base64");
  if (buf.length < 18) return { deviceType: 0, name: "" };
  const deviceType = (buf[0] >> 1) & 0x07;
  const nameLen = buf[17];
  const name =
    nameLen > 0 && buf.length >= 18 + nameLen
      ? buf.subarray(18, 18 + nameLen).toString("utf8")
      : "";
  return { deviceType, name };
}

export function inferMimeAndType(fileName) {
  const ext = path.extname(fileName).toLowerCase();
  const map = {
    ".jpg": ["image/jpeg", 1],
    ".jpeg": ["image/jpeg", 1],
    ".png": ["image/png", 1],
    ".gif": ["image/gif", 1],
    ".webp": ["image/webp", 1],
    ".heic": ["image/heic", 1],
    ".mp4": ["video/mp4", 2],
    ".mkv": ["video/x-matroska", 2],
    ".mov": ["video/quicktime", 2],
    ".webm": ["video/webm", 2],
    ".apk": ["application/vnd.android.package-archive", 3],
    ".mp3": ["audio/mpeg", 4],
    ".wav": ["audio/wav", 4],
    ".m4a": ["audio/mp4", 4],
    ".ogg": ["audio/ogg", 4],
    ".flac": ["audio/flac", 4],
    ".pdf": ["application/pdf", 5],
    ".txt": ["text/plain", 5],
    ".doc": ["application/msword", 5],
    ".docx": ["application/vnd.openxmlformats-officedocument.wordprocessingml.document", 5],
    ".csv": ["text/csv", 5],
    ".json": ["application/json", 5],
  };
  const [mimeType, fileType] = map[ext] || ["application/octet-stream", 0];
  return { mimeType, fileType };
}

function buildFileInfo(filePath) {
  const stat = fs.statSync(filePath);
  const name = path.basename(filePath);
  const { mimeType, fileType } = inferMimeAndType(name);
  return { name, filePath, size: stat.size, mimeType, fileType };
}

function getLocalIPv4s() {
  const list = Object.entries(os.networkInterfaces()).flatMap(([name, addrs]) =>
    (addrs || [])
      .filter((addr) => addr.family === "IPv4" && !addr.internal)
      .map((addr) => ({ name, address: addr.address }))
  );
  list.sort((a, b) => {
    const aPref = /^(wl|wlan|wi-?fi|en|eth)/i.test(a.name) ? 0 : 1;
    const bPref = /^(wl|wlan|wi-?fi|en|eth)/i.test(b.name) ? 0 : 1;
    return aPref - bPref;
  });
  return list.map((x) => x.address);
}

function encodeDnsName(name) {
  const labels = name.replace(/\.$/, "").split(".").filter(Boolean);
  const parts = [];
  for (const label of labels) {
    const buf = Buffer.from(label, "utf8");
    parts.push(Buffer.from([buf.length]), buf);
  }
  parts.push(Buffer.from([0x00]));
  return Buffer.concat(parts);
}

function encodeDnsQuery(questions, id = 0) {
  const header = Buffer.alloc(12);
  header.writeUInt16BE(id, 0);
  header.writeUInt16BE(0x0000, 2);
  header.writeUInt16BE(questions.length, 4);

  const chunks = [header];
  for (const q of questions) {
    const tail = Buffer.alloc(4);
    tail.writeUInt16BE(q.type, 0);
    tail.writeUInt16BE(q.qclass ?? 1, 2);
    chunks.push(encodeDnsName(q.name), tail);
  }
  return Buffer.concat(chunks);
}

function readDnsName(buf, startOffset) {
  const labels = [];
  let pos = startOffset;
  let nextOffset = startOffset;
  let jumped = false;
  let jumps = 0;

  while (pos < buf.length) {
    const len = buf[pos];
    if (len === 0) {
      if (!jumped) nextOffset = pos + 1;
      break;
    }
    if ((len & 0xc0) === 0xc0) {
      if (pos + 1 >= buf.length) break;
      const ptr = ((len & 0x3f) << 8) | buf[pos + 1];
      if (!jumped) {
        nextOffset = pos + 2;
        jumped = true;
      }
      if (++jumps > 20 || ptr >= buf.length) break;
      pos = ptr;
      continue;
    }
    if (pos + 1 + len > buf.length) break;
    labels.push(buf.subarray(pos + 1, pos + 1 + len).toString("utf8"));
    pos += 1 + len;
  }
  return { name: labels.join("."), nextOffset };
}

function decodeDnsPacket(buf) {
  if (buf.length < 12) return null;
  const id = buf.readUInt16BE(0);
  const flags = buf.readUInt16BE(2);
  const qdcount = buf.readUInt16BE(4);
  const ancount = buf.readUInt16BE(6);
  const nscount = buf.readUInt16BE(8);
  const arcount = buf.readUInt16BE(10);

  let offset = 12;
  for (let i = 0; i < qdcount; i++) {
    const { nextOffset } = readDnsName(buf, offset);
    if (nextOffset <= offset || nextOffset + 4 > buf.length) return null;
    offset = nextOffset + 4;
  }

  const records = [];
  const totalRecords = ancount + nscount + arcount;
  for (let i = 0; i < totalRecords; i++) {
    const { name, nextOffset } = readDnsName(buf, offset);
    if (nextOffset <= offset || nextOffset + 10 > buf.length) break;
    offset = nextOffset;

    const type = buf.readUInt16BE(offset);
    const ttl = buf.readUInt32BE(offset + 4);
    const rdlength = buf.readUInt16BE(offset + 8);
    const rdataStart = offset + 10;
    const rdataEnd = rdataStart + rdlength;
    if (rdataEnd > buf.length) break;

    let data = null;
    if (type === DNS_TYPE.A && rdlength === 4) {
      data = `${buf[rdataStart]}.${buf[rdataStart + 1]}.${buf[rdataStart + 2]}.${buf[rdataStart + 3]}`;
    } else if (type === DNS_TYPE.PTR) {
      data = readDnsName(buf, rdataStart).name;
    } else if (type === DNS_TYPE.TXT) {
      const entries = [];
      let p = rdataStart;
      while (p < rdataEnd) {
        const l = buf[p++];
        if (p + l > rdataEnd) break;
        entries.push(buf.subarray(p, p + l).toString("utf8"));
        p += l;
      }
      data = entries;
    } else if (type === DNS_TYPE.SRV && rdlength >= 6) {
      data = {
        priority: buf.readUInt16BE(rdataStart),
        weight: buf.readUInt16BE(rdataStart + 2),
        port: buf.readUInt16BE(rdataStart + 4),
        target: readDnsName(buf, rdataStart + 6).name,
      };
    }
    if (data !== null) records.push({ name, type, ttl, data });
    offset = rdataEnd;
  }
  return { id, isResponse: (flags & 0x8000) !== 0, records };
}

/**
 * Full mDNS PTR/SRV/TXT/A discovery matching qss.js, returning all resolved peers.
 */
export function discoverReceivers({ timeoutMs = 4000, serviceType = SERVICE_TYPE } = {}) {
  return new Promise((resolve) => {
    const serviceSuffix = serviceType.toLowerCase();
    const instances = new Set();
    const srvMap = new Map();
    const txtMap = new Map();
    const txtIpMap = new Map();
    const rinfoIpMap = new Map();
    const aMap = new Map();
    const localIps = getLocalIPv4s();

    const unicastSock = dgram.createSocket({ type: "udp4" });
    const mcastSock = dgram.createSocket({ type: "udp4", reuseAddr: true });
    let unicastReady = false;
    let mcastReady = false;

    const safeClose = (sock) => {
      try { sock.close(); } catch { }
    };

    const collectPeers = () => {
      const byKey = new Map();
      for (const instKey of instances) {
        const srv = srvMap.get(instKey);
        if (!srv?.port) continue;
        const host =
          aMap.get(srv.target.toLowerCase()) ||
          txtIpMap.get(instKey) ||
          rinfoIpMap.get(instKey);
        if (!host) continue;
        const txt = txtMap.get(instKey);
        const name = txt?.name || instKey.split(".")[0];
        const key = `${host}:${srv.port}`;
        byKey.set(key, {
          id: key,
          host,
          port: srv.port,
          name,
          deviceType: txt?.deviceType ?? 0,
          instance: instKey,
        });
      }
      return [...byKey.values()];
    };

    const sendQuestions = (questions, directHost = null) => {
      if (unicastReady) {
        const uniPkt = encodeDnsQuery(questions, crypto.randomInt(1, 0xffff));
        unicastSock.send(uniPkt, MDNS_PORT, MDNS_ADDR);
        if (directHost) unicastSock.send(uniPkt, MDNS_PORT, directHost);
      }
      if (mcastReady) {
        const mcastPkt = encodeDnsQuery(questions, 0);
        mcastSock.send(mcastPkt, MDNS_PORT, MDNS_ADDR);
      }
    };

    const onMessage = (msg, rinfo) => {
      const packet = decodeDnsPacket(msg);
      if (!packet || !packet.isResponse) return;

      const followUp = [];
      for (const rec of packet.records) {
        if (rec.ttl === 0) continue;
        const recName = rec.name.toLowerCase();

        if (rec.type === DNS_TYPE.PTR && recName === serviceSuffix) {
          const instRaw = rec.data;
          const instKey = instRaw.toLowerCase();
          if (!instances.has(instKey)) {
            instances.add(instKey);
            rinfoIpMap.set(instKey, rinfo.address);
            followUp.push(
              { name: instRaw, type: DNS_TYPE.SRV },
              { name: instRaw, type: DNS_TYPE.TXT }
            );
          }
        } else if (rec.type === DNS_TYPE.SRV && recName.endsWith(serviceSuffix)) {
          instances.add(recName);
          srvMap.set(recName, rec.data);
          if (!rinfoIpMap.has(recName)) rinfoIpMap.set(recName, rinfo.address);
          if (!aMap.has(rec.data.target.toLowerCase())) {
            followUp.push({ name: rec.data.target, type: DNS_TYPE.A });
          }
        } else if (rec.type === DNS_TYPE.TXT && recName.endsWith(serviceSuffix)) {
          const nEntry = rec.data.find((p) => p.startsWith("n="));
          if (nEntry) txtMap.set(recName, parseTxtN(nEntry.slice(2)));
          const ipv4Entry = rec.data.find((p) => p.startsWith("IPv4="));
          if (ipv4Entry) txtIpMap.set(recName, ipv4Entry.slice(5));
        } else if (rec.type === DNS_TYPE.A) {
          aMap.set(recName, rec.data);
        }
      }
      if (followUp.length) sendQuestions(followUp, rinfo.address);
    };

    unicastSock.on("message", onMessage);
    mcastSock.on("message", onMessage);
    unicastSock.on("error", () => { });
    mcastSock.on("error", () => { });

    const primaryIp = localIps[0] || "0.0.0.0";
    unicastSock.bind(0, primaryIp, () => {
      unicastReady = true;
      try {
        unicastSock.setMulticastInterface(primaryIp);
        unicastSock.setMulticastTTL(255);
      } catch { }
      sendQuestions([{ name: serviceType, type: DNS_TYPE.PTR }]);
    });

    mcastSock.bind(MDNS_PORT, () => {
      mcastReady = true;
      for (const ip of localIps) {
        try { mcastSock.addMembership(MDNS_ADDR, ip); } catch { }
      }
      try {
        mcastSock.addMembership(MDNS_ADDR);
        mcastSock.setMulticastTTL(255);
        mcastSock.setMulticastLoopback(true);
      } catch { }
      sendQuestions([{ name: serviceType, type: DNS_TYPE.PTR }]);
    });

    const queryTimer = setInterval(() => {
      sendQuestions([{ name: serviceType, type: DNS_TYPE.PTR }]);
    }, 1200);

    setTimeout(() => {
      clearInterval(queryTimer);
      safeClose(unicastSock);
      safeClose(mcastSock);
      resolve(collectPeers());
    }, timeoutMs);
  });
}

class QuickShareSenderSession extends EventEmitter {
  constructor(socket, fileInfo, { deviceName = DEFAULT_DEVICE_NAME, osType = DEFAULT_OS_TYPE }, onSettled) {
    super();
    this.socket = socket;
    this.fileInfo = fileInfo;
    this.deviceName = deviceName;
    this.osType = osType;
    this.onSettled = onSettled;
    this.transferDone = false;
    this.rxBuffer = Buffer.alloc(0);
    this.state = "INIT";
    this.settled = false;
    this.endpointId = randomEndpointId();
    this.ecdh = crypto.createECDH("prime256v1");
    this.ecdh.generateKeys();

    this.clientInitRaw = null;
    this.serverInitRaw = null;
    this.clientFinishRaw = null;

    this.encryptKey = null;
    this.sendHmacKey = null;
    this.decryptKey = null;
    this.recvHmacKey = null;
    this.sendSeq = 0;
    this.recvSeq = 0;

    this.incomingBytesPayloads = new Map();
    this.sentPairedKeyResult = false;
    this.gotPeerPairedKeyResult = false;
    this.sentIntroduction = false;
    this.filePayloadId = randomPositiveInt64();
    this.fileAttachmentId = randomPositiveInt64();
    this.sendingFile = false;
  }

  settle(err, result) {
    if (this.settled) return;
    this.settled = true;
    this.onSettled(err, result);
  }

  sendRawFrame(buf) {
    if (this.socket.destroyed || !this.socket.writable) return false;
    return this.socket.write(encodeLengthPrefixed(buf));
  }

  sendOfflineFrame(v1Obj) {
    return this.sendRawFrame(Buffer.from(OfflineFrame.encode(OfflineFrame.create({ version: 1, v1: v1Obj })).finish()));
  }

  sendEncryptedOfflineFrame(v1Obj) {
    const plainOfflineBytes = Buffer.from(
      OfflineFrame.encode(OfflineFrame.create({ version: 1, v1: v1Obj })).finish()
    );
    this.sendSeq += 1;
    const d2dBytes = Buffer.from(
      DeviceToDeviceMessage.encode(
        DeviceToDeviceMessage.create({ message: plainOfflineBytes, sequence_number: this.sendSeq })
      ).finish()
    );
    const iv = crypto.randomBytes(16);
    const cipher = crypto.createCipheriv("aes-256-cbc", this.encryptKey, iv);
    const encryptedBody = Buffer.concat([cipher.update(d2dBytes), cipher.final()]);

    const habBytes = Buffer.from(
      HeaderAndBody.encode(
        HeaderAndBody.create({
          header: {
            signature_scheme: 1,
            encryption_scheme: 2,
            iv,
            public_metadata: Buffer.from([0x08, 0x0d, 0x10, 0x01]),
          },
          body: encryptedBody,
        })
      ).finish()
    );
    const signature = crypto.createHmac("sha256", this.sendHmacKey).update(habBytes).digest();
    return this.sendRawFrame(
      Buffer.from(SecureMessage.encode(SecureMessage.create({ header_and_body: habBytes, signature })).finish())
    );
  }

  sendEncryptedPayloadTransfer(payloadTransferObj) {
    return this.sendEncryptedOfflineFrame({ type: 3, payload_transfer: payloadTransferObj });
  }

  sendEncryptedBytesPayload(sharingFrameObj) {
    const sharingBytes = Buffer.from(
      SharingFrame.encode(
        SharingFrame.create({ version: 1, v1: SharingV1Frame.create(sharingFrameObj) })
      ).finish()
    );
    const payloadId = randomPositiveInt64();
    const payloadHeader = { id: payloadId, type: 1, total_size: sharingBytes.length, is_sensitive: false };
    this.sendEncryptedPayloadTransfer({
      packet_type: 1,
      payload_header: payloadHeader,
      payload_chunk: { flags: 0, offset: 0, body: sharingBytes },
    });
    this.sendEncryptedPayloadTransfer({
      packet_type: 1,
      payload_header: payloadHeader,
      payload_chunk: { flags: 1, offset: sharingBytes.length, body: Buffer.alloc(0) },
    });
  }

  sendDisconnection({ requestSafe = false, ackSafe = false } = {}) {
    if (this.socket.destroyed || !this.socket.writable) return;
    this.sendEncryptedOfflineFrame({
      type: 6,
      disconnection: { request_safe_to_disconnect: requestSafe, ack_safe_to_disconnect: ackSafe },
    });
  }

  start() {
    this.sendOfflineFrame({
      type: 1,
      connection_request: {
        endpoint_id: this.endpointId,
        endpoint_name: this.deviceName,
        nonce: crypto.randomInt(1, 0x7fffffff),
        mediums: [5],
        endpoint_info: buildEndpointInfo(this.deviceName, DEFAULT_DEVICE_TYPE),
        keep_alive_interval_millis: 5000,
        keep_alive_timeout_millis: 30000,
      },
    });

    const pub = this.ecdh.getPublicKey();
    const genPubBytes = GenericPublicKey.encode(
      GenericPublicKey.create({
        type: 1,
        ec_p256_public_key: {
          x: toJavaBigIntBytes(pub.subarray(1, 33)),
          y: toJavaBigIntBytes(pub.subarray(33, 65)),
        },
      })
    ).finish();

    const clientFinishData = Ukey2ClientFinished.encode(
      Ukey2ClientFinished.create({ public_key: genPubBytes })
    ).finish();
    this.clientFinishRaw = Buffer.from(
      Ukey2Message.encode(Ukey2Message.create({ message_type: 4, message_data: clientFinishData })).finish()
    );

    const commitment = crypto.createHash("sha512").update(this.clientFinishRaw).digest();
    const clientInitData = Ukey2ClientInit.encode(
      Ukey2ClientInit.create({
        version: 1,
        random: crypto.randomBytes(32),
        cipher_commitments: [{ handshake_cipher: 100, commitment }],
        next_protocol: "AES_256_CBC-HMAC_SHA256",
      })
    ).finish();
    this.clientInitRaw = Buffer.from(
      Ukey2Message.encode(Ukey2Message.create({ message_type: 2, message_data: clientInitData })).finish()
    );

    this.sendRawFrame(this.clientInitRaw);
    this.state = "WAIT_SERVER_INIT";
  }

  onData(chunk) {
    this.rxBuffer = Buffer.concat([this.rxBuffer, chunk]);
    while (this.rxBuffer.length >= 4) {
      const len = this.rxBuffer.readUInt32BE(0);
      if (len > 10 * 1024 * 1024) {
        this.socket.destroy();
        this.settle(new Error(`Invalid frame length: ${len}`));
        return;
      }
      if (this.rxBuffer.length < 4 + len) break;
      const frame = this.rxBuffer.subarray(4, 4 + len);
      this.rxBuffer = this.rxBuffer.subarray(4 + len);
      this.handleFrame(frame);
    }
  }

  handleFrame(frameBytes) {
    try {
      if (this.state === "WAIT_SERVER_INIT") {
        this.serverInitRaw = frameBytes;
        const ukeyMsg = Ukey2Message.decode(frameBytes);
        if (ukeyMsg.message_type !== 3) throw new Error(`Expected SERVER_INIT, got ${ukeyMsg.message_type}`);

        const serverInit = Ukey2ServerInit.decode(ukeyMsg.message_data);
        const peerKey = GenericPublicKey.decode(serverInit.public_key);
        const peerUncompressed = Buffer.concat([
          Buffer.from([0x04]),
          fromTwosComplement(peerKey.ec_p256_public_key.x),
          fromTwosComplement(peerKey.ec_p256_public_key.y),
        ]);
        const dhs = crypto.createHash("sha256").update(this.ecdh.computeSecret(peerUncompressed)).digest();
        const transcript = Buffer.concat([this.clientInitRaw, this.serverInitRaw]);
        const nextSecret = hkdfSha256(dhs, Buffer.from("UKEY2 v1 next"), transcript, 32);
        const authString = hkdfSha256(dhs, Buffer.from("UKEY2 v1 auth"), transcript, 32);
        const pin = derivePin(authString);

        const clientD2dKey = hkdfSha256(nextSecret, D2D_SALT, Buffer.from("client"), 32);
        const serverD2dKey = hkdfSha256(nextSecret, D2D_SALT, Buffer.from("server"), 32);
        const keychainSalt = crypto.createHash("sha256").update("SecureMessage").digest();

        this.encryptKey = hkdfSha256(clientD2dKey, keychainSalt, Buffer.from("ENC:2"), 32);
        this.sendHmacKey = hkdfSha256(clientD2dKey, keychainSalt, Buffer.from("SIG:1"), 32);
        this.decryptKey = hkdfSha256(serverD2dKey, keychainSalt, Buffer.from("ENC:2"), 32);
        this.recvHmacKey = hkdfSha256(serverD2dKey, keychainSalt, Buffer.from("SIG:1"), 32);

        this.emit("pin", pin);

        this.sendRawFrame(this.clientFinishRaw);
        this.sendOfflineFrame({
          type: 2,
          connection_response: {
            status: 0,
            response: 1,
            os_info: { type: this.osType },
            multiplex_socket_bitmask: 0,
            nearby_connections_version: 1,
            safe_to_disconnect_version: 1,
            keep_alive_timeout_millis: 5000,
          },
        });
        this.state = "WAIT_PEER_CONNECTION_RESPONSE";
        return;
      }

      if (this.state === "WAIT_PEER_CONNECTION_RESPONSE") {
        const offline = OfflineFrame.decode(frameBytes);
        const resp = offline.v1?.connection_response;
        if (offline.v1?.type !== 2 || (resp?.response !== 1 && resp?.status !== 0)) {
          throw new Error("Peer rejected connection");
        }
        this.state = "ENCRYPTED";
        this.sendEncryptedBytesPayload({
          type: 3,
          paired_key_encryption: {
            secret_id_hash: crypto.randomBytes(6),
            signed_data: crypto.randomBytes(72),
          },
        });
        return;
      }

      const secMsg = SecureMessage.decode(frameBytes);
      const expected = crypto.createHmac("sha256", this.recvHmacKey).update(secMsg.header_and_body).digest();
      if (!crypto.timingSafeEqual(secMsg.signature, expected)) throw new Error("HMAC mismatch");

      const hab = HeaderAndBody.decode(secMsg.header_and_body);
      const decipher = crypto.createDecipheriv("aes-256-cbc", this.decryptKey, hab.header.iv);
      const d2dMsg = DeviceToDeviceMessage.decode(Buffer.concat([decipher.update(hab.body), decipher.final()]));
      this.recvSeq += 1;
      if (d2dMsg.sequence_number !== this.recvSeq) throw new Error("Sequence mismatch");

      const v1 = OfflineFrame.decode(d2dMsg.message).v1;
      if (v1?.type === 5) {
        this.sendEncryptedOfflineFrame({ type: 5, keep_alive: { ack: true } });
        return;
      }
      if (v1?.type === 6) {
        if (v1.disconnection?.request_safe_to_disconnect) this.sendDisconnection({ ackSafe: true });
        this.socket.end();
        if (!this.transferDone) {
          this.settle(new Error("Peer disconnected"));
        }
        return;
      }

      if (v1?.type === 3 && v1.payload_transfer) this.handlePayloadTransfer(v1.payload_transfer);
    } catch (err) {
      this.socket.destroy();
      this.settle(err);
    }
  }

  maybeSendIntroduction() {
    if (this.sentIntroduction || !this.sentPairedKeyResult || !this.gotPeerPairedKeyResult) return;
    this.sentIntroduction = true;
    this.sendEncryptedBytesPayload({
      type: 1,
      introduction: {
        file_metadata: [{
          name: this.fileInfo.name,
          type: this.fileInfo.fileType,
          payload_id: this.filePayloadId,
          size: this.fileInfo.size,
          mime_type: this.fileInfo.mimeType,
          id: this.fileAttachmentId,
        }],
      },
    });
  }

  async sendFile() {
    if (this.sendingFile) return;
    this.sendingFile = true;
    const header = {
      id: this.filePayloadId,
      type: 2,
      total_size: this.fileInfo.size,
      is_sensitive: false,
      file_name: this.fileInfo.name,
    };
    let offset = 0;
    const stream = fs.createReadStream(this.fileInfo.filePath, { highWaterMark: FILE_CHUNK_SIZE });
    for await (const chunk of stream) {
      if (this.socket.destroyed) return;
      const ok = this.sendEncryptedPayloadTransfer({
        packet_type: 1,
        payload_header: header,
        payload_chunk: { flags: 0, offset, body: chunk },
      });
      offset += chunk.length;
      this.emit("progress", { sent: offset, total: this.fileInfo.size, fileName: this.fileInfo.name });
      if (!ok) await new Promise((resolve) => this.socket.once("drain", resolve));
    }
    this.sendEncryptedPayloadTransfer({
      packet_type: 1,
      payload_header: header,
      payload_chunk: { flags: 1, offset, body: Buffer.alloc(0) },
    });
  }

  handlePayloadTransfer(pt) {
    if (pt.packet_type === 2 && pt.control_message) {
      const id = pt.payload_header?.id?.toString();
      const event = pt.control_message.event;
      if (id === this.filePayloadId) {
        if (event === 3) {
          this.transferDone = true;
          this.sendDisconnection({ requestSafe: true });
          this.settle(null, { fileName: this.fileInfo.name, bytesSent: this.fileInfo.size });
          setTimeout(() => this.socket.end(), 200);
        } else if (event === 1 || event === 2) {
          this.sendDisconnection({ requestSafe: true });
          this.socket.end();
          if (!this.transferDone) {
            this.settle(new Error(`Receiver aborted transfer (event=${event})`));
          }
        }
      }

      return;
    }
    if (!pt.payload_header || !pt.payload_chunk || pt.packet_type !== 1 || pt.payload_header.type !== 1) return;

    const id = pt.payload_header.id.toString();
    const entry = this.incomingBytesPayloads.get(id) || { chunks: [], receivedBytes: 0 };
    if (pt.payload_chunk.body?.length) {
      entry.chunks.push(pt.payload_chunk.body);
      entry.receivedBytes += pt.payload_chunk.body.length;
    }
    if ((pt.payload_chunk.flags & 1) !== 1) {
      this.incomingBytesPayloads.set(id, entry);
      return;
    }
    this.incomingBytesPayloads.delete(id);

    this.sendEncryptedPayloadTransfer({
      packet_type: 2,
      payload_header: { id, type: 1 },
      control_message: { event: 3, offset: String(entry.receivedBytes) },
    });
    if (entry.receivedBytes === 0) return;

    const sharingV1 = SharingFrame.decode(Buffer.concat(entry.chunks, entry.receivedBytes)).v1;
    if (sharingV1?.type === 3) {
      this.sendEncryptedBytesPayload({ type: 4, paired_key_result: { status: 3, os_type: this.osType } });
      this.sentPairedKeyResult = true;
      this.maybeSendIntroduction();
    } else if (sharingV1?.type === 4) {
      this.gotPeerPairedKeyResult = true;
      this.maybeSendIntroduction();
    } else if (sharingV1?.type === 2) {
      if (sharingV1.connection_response?.status === 1) {
        this.emit("accepted");
        this.sendFile().catch((err) => {
          this.socket.destroy();
          this.settle(err);
        });
      } else {
        this.sendDisconnection({ requestSafe: true });
        this.socket.end();
        this.settle(new Error("Receiver rejected transfer"));
      }
    }
  }
}

export function startQuickShareSend({
  filePath,
  host,
  port,
  deviceName = DEFAULT_DEVICE_NAME,
  osType = DEFAULT_OS_TYPE,
  timeoutMs = 60000,
  onPin,
  onAccepted,
  onProgress,
  onComplete,
  onError,
}) {
  if (!host || !port) {
    throw new Error("A selected device with host and port is required");
  }
  const fileInfo = buildFileInfo(filePath);
  const socket = net.connect(Number(port), host);
  socket.setNoDelay?.(true);

  let done = false;
  const timer = setTimeout(() => {
    if (done) return;
    done = true;
    socket.destroy();
    onError?.(new Error("Quick Share transfer timed out"));
  }, timeoutMs);

  const session = new QuickShareSenderSession(socket, fileInfo, { deviceName, osType }, (err, res) => {
    if (done) return;
    done = true;
    clearTimeout(timer);
    if (err) onError?.(err);
    else onComplete?.(res);
  });

  if (onPin) session.on("pin", onPin);
  if (onAccepted) session.on("accepted", onAccepted);
  if (onProgress) session.on("progress", onProgress);

  socket.on("connect", () => session.start());
  socket.on("data", (chunk) => session.onData(chunk));
  socket.on("error", (err) => {
    if (done) return;
    if (session.transferDone) return;
    done = true;
    clearTimeout(timer);
    socket.destroy();
    onError?.(err);
  });

  return {
    fileInfo,
    cancel() {
      if (done) return;
      done = true;
      clearTimeout(timer);
      session.sendDisconnection({ requestSafe: true });
      socket.destroy();
    },
  };
}

export async function sendQuickShareFile(opts) {
  return new Promise((resolve, reject) => {
    startQuickShareSend({
      ...opts,
      onComplete: resolve,
      onError: reject,
    });
  });
}

