// The data seam's bytes, and the store's presence calls (below), for
// prelude.js: native request bytes, base64 for what crosses the seam
// as JSON, a string's UTF-8 length, a stream message's data, a long
// poll's terms as the seam carries them (LLP 1016.000 D8), an upload's
// option and events, and a fetch's body and file options. Natively a
// binary message (a byte stream's bytes, a socket's frame; LLP 1016.000)
// names only its size, and the host fills an ArrayBuffer of it through the
// bytes door (op 9, js/src/crypto.rs): base64 decoded byte by byte in the
// interpreter cost 1.8 ms a 12 KB message. Evaluated just before the
// prelude's scripts, whose prelude.js takes `__exact_binary` and deletes
// it: natively, and on the web in the module realm's iframe
// (module-glue.js) or its worker (module-worker.js).
(function (global) {
  "use strict";
  var door = global.__exact_bytes; // natively; prelude.js takes it from the global
  var StreamBody = global.__exact_stream_body || global.Response;
  delete global.__exact_stream_body;
  var ReadableStreamCtor = global.ReadableStream;
  var streamLocked =
    ReadableStreamCtor && Object.getOwnPropertyDescriptor(ReadableStreamCtor.prototype, "locked").get;
  var streamGetReader = ReadableStreamCtor && ReadableStreamCtor.prototype.getReader;
  var streamCancel = ReadableStreamCtor && ReadableStreamCtor.prototype.cancel;
  function isReadableStream(value) {
    return value !== null && typeof value === "object" && streamLocked && holds(streamLocked, value);
  }
  function fromBase64(text) {
    return Uint8Array.from(global.atob(text), function (c) {
      return c.charCodeAt(0);
    });
  }
  var BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  var encodeBase64 = Uint8Array.prototype.toBase64;
  function toBase64(bytes) {
    if (encodeBase64) return encodeBase64.call(bytes);
    var out = [], n = bytes.length;
    for (var i = 0; i < n; i += 3) {
      var v = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
      out.push(BASE64[v >> 18] + BASE64[(v >> 12) & 63] +
        (i + 1 < n ? BASE64[(v >> 6) & 63] : "=") + (i + 2 < n ? BASE64[v & 63] : "="));
    }
    return out.join("");
  }
  // Native fetches copy the extracted body into the request while
  // admitting its metadata. The web's string door carries base64.
  // `blob`: a page Blob body, which the page reads (js/src/fetch.js `pageBlob`).
  function sendRequest(host, ticket, wire, bytes, blob) {
    if (door && bytes) door(11, ticket + " " + wire, slot(viewSlots[0], bytes));
    else return host(1, String(ticket), wire, blob);
  }
  // A string's UTF-8 bytes as TextEncoder makes them: a pair is 4, a lone
  // surrogate its replacement character's 3.
  function utf8Length(s) {
    var n = 0;
    for (var i = 0; i < s.length; i++) {
      var c = s.charCodeAt(i);
      if (c < 0x80) n += 1;
      else if (c < 0x800) n += 2;
      else if (c >= 0xd800 && c < 0xdc00 && i + 1 < s.length && (s.charCodeAt(i + 1) & 0xfc00) === 0xdc00) {
        n += 4;
        i++;
      } else n += 3;
    }
    return n;
  }
  function bytesFromHost(size) {
    var buffer = new ArrayBuffer(size);
    door(9, "", buffer);
    return buffer;
  }
  // A stream message's `data`: bytes filled by the host, base64 carried as JSON in the browser, or text.
  function messageData(message) {
    if (message.size !== undefined) return bytesFromHost(message.size);
    return message.binary !== undefined ? fromBase64(message.binary).buffer : message.data;
  }
  // LLP 1133.003 §9's gate, until `VideoDecoder`: a chunk's bytes copied
  // into the host and dropped (bytes door op 8). prelude.js installs it as
  // `__exact_gate_decode` under the agent only.
  function gateDecode(track, type, timestamp, data) {
    door(8, data.byteOffset + " " + data.byteLength, data.buffer);
  }
  // `exactLongPoll` (LLP 1016.000 D8), checked as the web's ts-stream.js checks it (names in code points, `from` a
  // member or two joined by one `.`): the op's `long_poll`, nothing when there is none, or why it is refused.
  function longPollOf(init, stream, method, url) {
    var poll = init ? init.exactLongPoll : undefined,
      name = function (k) {
        var v = poll[k],
          n = typeof v === "string" ? Array.from(v).length : 0;
        return n > 0 && n <= 256 ? v : null;
      };
    if (poll === undefined) return undefined;
    if (!stream) return "exactLongPoll asks again for an answer that keeps coming: give exactStream too";
    if (/^wss?:/i.test(String(url))) return "exactLongPoll: a long poll is HTTP, not a WebSocket";
    if (method !== "GET") return "exactLongPoll: a long poll asks with GET";
    if (poll === null || typeof poll !== "object") return "exactLongPoll is { cursor, from }";
    if (!name("cursor")) return "exactLongPoll.cursor is the query parameter the cursor goes in, a name";
    var parts = name("from") ? poll.from.split(".") : [];
    if (
      !parts.length ||
      parts.length > 2 ||
      parts.some(function (p) {
        return !p;
      })
    )
      return "exactLongPoll.from is the reply's field the cursor comes from, a name, or two joined by one `.`";
    if (poll.sameCursor !== undefined && poll.sameCursor !== "heartbeat" && poll.sameCursor !== "event")
      return 'exactLongPoll.sameCursor is "heartbeat" (the default) or "event"';
    return { cursor: poll.cursor, from: poll.from, same_cursor_event: poll.sameCursor === "event" ? true : undefined };
  }
  // `exactUploadProgress` (LLP 1016.000 D10), checked as the runner and the web's
  // ts-stream.js check it: true for an upload whose stream reports its progress, nothing, or why it is refused.
  function uploadOf(init, stream, method, url) {
    var upload = init ? init.exactUploadProgress : undefined;
    if (upload === undefined || upload === false) return undefined;
    if (upload !== true) return "exactUploadProgress is true or false";
    if (!stream) return "exactUploadProgress reports an upload's progress to its stream: give exactStream too";
    if (/^wss?:/i.test(String(url))) return "exactUploadProgress: a WebSocket sends no body";
    if (/^[a-z][a-z0-9+.-]*:/i.test(String(url)) && !/^https?:/i.test(String(url)))
      return "exactUploadProgress: an upload is an http: or https: request";
    if (init.exactLongPoll !== undefined) return "exactUploadProgress: a long poll sends no body";
    if (method === "GET" || method === "HEAD") return "exactUploadProgress: a GET or HEAD request sends no body";
    return true;
  }
  // `exactIdleTimeout` (LLP 1016.000 D11): why it is refused, if it is. `taken`: a WebSocket, event or byte stream,
  // a `ws:`, `wss:`, `http:` or `https:` one that is no listener, child, upload or long poll.
  // Protocol names, never credentials (LLP 1016.000; RFC 7230 token).
  function socketProtocols(value, socket) {
    if (value === undefined) return [];
    if (!socket) throw new TypeError("exactProtocols: only a WebSocket stream takes protocols");
    if (!Array.isArray(value)) throw new TypeError("exactProtocols must be an array of protocol names");
    var names = [];
    for (var name of value) {
      if (typeof name !== "string" || !/^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(name))
        throw new TypeError(`invalid WebSocket protocol ${JSON.stringify(name)}: expected a non-empty RFC 7230 token`);
      if (names.includes(name)) throw new TypeError(`duplicate WebSocket protocol ${JSON.stringify(name)}`);
      names.push(name);
    }
    return names;
  }

  function idleRefusal(idle, taken) {
    if (idle === undefined) return undefined;
    if (!Number.isInteger(idle) || idle < 1 || idle > 3600000)
      return "exactIdleTimeout must be an integer number of milliseconds from 1 to 3600000";
    return taken ? undefined : "exactIdleTimeout: only a WebSocket, event or byte stream takes an idle timeout";
  }
  // `exactStreamOpen` (LLP 1016.000 D12): true when an HTTP(S) event or byte stream asks for an `open` event
  // carrying the 2xx response status and immutable Headers, nothing when absent/false, or a refusal's words.
  function streamOpenOf(init, stream, url, listen, own, child) {
    var open = init ? init.exactStreamOpen : undefined;
    if (open === undefined || open === false) return undefined;
    if (open !== true) return "exactStreamOpen is true or false";
    if (!stream)
      return "exactStreamOpen reports an HTTP stream's response head on open: give exactStream too";
    var text = String(url);
    if (
      listen ||
      own ||
      child ||
      init.exactLongPoll !== undefined ||
      init.exactUploadProgress === true ||
      (/^[a-z][a-z0-9+.-]*:/i.test(text) && !/^https?:/i.test(text))
    )
      return "exactStreamOpen: only an HTTP event or byte stream takes exactStreamOpen";
    return true;
  }
  // An upload's event for its mapper, as XMLHttpRequest names them: `progress` for the host's count of the body's
  // bytes sent, and `load` for the reply, whatever its status, which ends the stream.
  function uploadEvent(o) {
    if (o.response)
      return { type: "load", status: o.response.status, data: o.response.body, lastEventId: "", coalesced: 0 };
    var sent = JSON.parse(o.message.data);
    return {
      type: "progress",
      loaded: sent.loaded,
      total: sent.total,
      lengthComputable: true,
      data: "",
      lastEventId: "",
      coalesced: o.message.coalesced,
    };
  }
  // The store's presence calls (LLP 1133.010 D5), for prelude.js's `store`,
  // over its host door: a name's occupancy (op 18 kept, 19 locked or
  // pending, 20 this device keeps locked secrets now), and a call that waits
  // on the host's backend as a request of its own, whose reply carries an
  // unlocked value to its promise alone, never through the store. A refusal
  // whose message names its error (`InvalidAccessError: …`) carries that name.
  function presence(host, get, refuse) {
    function as(e, name) {
      Object.defineProperty(e, "name", { value: name, writable: true, configurable: true });
      Object.defineProperty(e, "code", { value: name, writable: true, enumerable: true, configurable: true });
      return e;
    }
    function named(e) {
      var m = /^(InvalidAccessError|NotSupportedError|NotReadableError): /.exec(e && e.message);
      return m ? as(e, m[1]) : e;
    }
    function call(op, name, options) {
      name = String(name);
      try {
        refuse("store." + op + "()");
        var locked = host(19, name, "") === "1";
        if (op === "unlock" && !locked) return Promise.resolve(get(name));
        if ((op === "unprotect" && !locked) || (op === "protect" && locked)) return Promise.resolve();
        if (op === "protect" && host(20, "", "") !== "1")
          throw new Error("NotSupportedError: " + name + " cannot be locked: this device keeps no locked secret now");
      } catch (e) {
        // The lock is read first: a refusal for want of a store names the operation called
        if (e && /^store\.locked: no store here/.test(e.message))
          e.message = e.message.replace("store.locked", "store." + op);
        return Promise.reject(named(e));
      }
      var body = JSON.stringify({
        presence: op,
        name: name,
        reason: options && options.reason != null ? String(options.reason) : "",
      });
      return global
        .fetch("exact-native:", { method: "POST", body: body, exactIndependentHttp: { maxResponseBytes: 1048576 } })
        .then(function (r) {
          return r.text().then(function (t) {
            var v = r.status === 200 ? JSON.parse(t) : { error: "UnknownError", message: t };
            if (v.error) throw as(new Error(v.message || v.error), v.error);
            return op === "unlock" ? (v.value == null ? null : v.value) : undefined;
          });
        });
    }
    return Object.freeze({
      door: function (op, a, b) {
        try {
          return host(op, a, b);
        } catch (e) {
          throw named(e);
        }
      },
      has: function (name) {
        refuse("store.has()");
        try {
          return host(18, String(name), "") === "1";
        } catch (e) {
          throw named(e);
        }
      },
      locked: function (name) {
        refuse("store.locked()");
        return host(19, String(name), "") === "1";
      },
      unlock: function (name, options) {
        return call("unlock", name, options);
      },
      protect: function (name) {
        return call("protect", name);
      },
      unprotect: function (name, options) {
        return call("unprotect", name, options);
      },
    });
  }
  // `exactBodyFrom` and `exactBodyTo` (LLP 1108 D6 R2), checked as the web's
  // ts-body-from.js checks them: a refusal's words, or undefined.
  function filePath(name, path) {
    if (typeof path !== "string" || path.slice(0, 5) !== "app:/") return name + " must be an app:/ path";
    if (utf8Length(path) > 4096) return name + ": a path is at most 4096 bytes";
    if (/(^|\/)\.\.?(\/|$)|\0/.test(path.slice(5))) return name + ": an app:/ path has no . or .. segment";
  }
  function fileRefusal(init, method, url, raw) {
    var from = init ? init.exactBodyFrom : undefined,
      to = init ? init.exactBodyTo : undefined,
      why;
    if (from !== undefined) {
      if ((why = filePath("exactBodyFrom", from))) return why;
      if (method === "GET" || method === "HEAD") return "fetch: a " + method + " request cannot have a body";
      if (raw != null) return "fetch: a request has one body: body or exactBodyFrom";
      if (init.exactStream !== undefined && /^wss?:/i.test(String(url)))
        return "exactBodyFrom: a WebSocket sends no body";
    }
    if (to !== undefined) {
      if ((why = filePath("exactBodyTo", to))) return why;
      if (init.exactStream !== undefined) return "exactBodyTo: a stream's body is its messages, not a file";
      if (method === "HEAD") return "exactBodyTo: a HEAD reply has no body to write";
    }
  }
  // The bytes `exactBodyTo` wrote, from the host's `:exact-body-to` pair
  // (the runner's `BODY_WRITTEN`), taken out of the reply's headers: no HTTP
  // header name has a colon. Undefined when the body was not written.
  function bodyWritten(reply) {
    for (var i = 0; i < reply.headers.length; i++)
      if (reply.headers[i][0] === ":exact-body-to") return Number(reply.headers.splice(i, 1)[0][1]);
  }

  // A resource's two-way socket (LLP 1016.000 D7): the handle its mapper
  // receives. Its state is what the mapper has seen: CONNECTING until
  // `open`, OPEN until the end, CLOSED once the stream ends or its answer
  // is let go. A mutation's synchronous source and the socket's own mapper
  // answering `open` or a `message` may send or close: each operation is
  // copied now, handed over with that turn's answer (`settle`,
  // `__exact_message`) and published once the commit that settles it stands.
  // An answer in flight's go to the host as each is made, in any turn of it (amendment of 2026-10-18).
  // A local listener's connections (LLP 1133.005 D6) take the same rules, each
  // connection a target of its own: its mapper sends only on the connection
  // whose `connection` or `message` event it answers. `env` is the prelude's
  // door and turn: the answer running, the mapper call, and any mapper call.
  var SOCKET_OPS = 256,
    SOCKET_BYTES = 1048576;
  function sockets(env) {
    var host = env.host;
    var closed = function (what) {
        return new DOMException("the " + (what || "socket") + " is not open", "InvalidStateError");
      },
      quota = function (what) {
        return new DOMException(what, "QuotaExceededError");
      };
    // The transport's bytes as this turn began, earlier turns' unsent ones and
    // an answer's this turn (door op 15; none on wasm, whose handle never
    // opens), as WHATWG's `bufferedAmount` counts them at a task's start. A
    // listener's connections are bounded by the host (D3).
    function buffered(owner) {
      if (owner.listen) return 0;
      try {
        return Number(host(15, String(owner.ticket), "")) || 0;
      } catch (e) {
        return 0;
      }
    }
    function bufferedMessages(owner) {
      if (owner.listen || owner.event) return 0;
      try {
        return Number(host(15, String(owner.ticket), "messages")) || 0;
      } catch (e) {
        return 0;
      }
    }
    function isOpen(owner, byMutation) {
      if (owner.state !== 1) return false;
      if (!owner.listen && !owner.event && !byMutation) {
        try {
          if (host(15, String(owner.ticket), "open") === "0") {
            owner.state = 3;
            return false;
          }
        } catch (e) {}
      }
      return true;
    }
    function isDataFrame(op) {
      return op.op === "text" || op.op === "binary";
    }
    function countsAsFrame(op) {
      return op.op !== "close" && op.op !== "notifyWhenLow";
    }
    function turn(owner) {
      var m = env.mapping();
      return m && m.owner === owner ? m : env.current();
    } // its own mapper's call, else the turn's
    // Stage `op` on `target` (the socket, or one connection of a listener),
    // whose `state` 1 is open; `byMutation`: its stream is a mutation's.
    function stage(owner, target, op, byMutation) {
      var call = turn(owner),
        mapping = env.mapping(),
        mapper = !!mapping && call === mapping,
        what = owner.listen ? "connection" : "socket";
      // A turn of an answer the runner still holds, in no mapper call: a resource's, or a mutation's after a source
      // that answered with a promise.
      var answer =
        !mapper &&
        !env.inMapper() &&
        !!call &&
        !call.replied &&
        !call.letGo &&
        (call.answer || (call.mutation && !call.sync && call.status === "pending"));
      if (!call || (!mapper && !answer && (!call.mutation || !call.sync)))
        throw new Error(
          what +
            "." +
            op.op.replace("text", "send").replace("binary", "send").replace("line", "send") +
            " is only available in a mutation's synchronous source, its " +
            (owner.listen ? "listener" : "socket") +
            "'s own mapper or an answer in flight"
        );
      if (!isOpen(owner, byMutation) || target.state !== 1 || (answer && byMutation)) throw closed(what);
      if (mapper && owner.listen && mapping.connection !== target) throw closed(what);
      if (answer) return sendNow(owner, target, call, op);
      if (!mapper && call.tickets.length) {
        call.socketConflict = true;
        throw new Error(env.conflict);
      }
      var ops = call.socketOps || (call.socketOps = []),
        bytes = op.size,
        mine = op.size,
        frames = 0,
        mineFrames = 0,
        kind = mapper ? "mapper call" : "mutation";
      for (var i = 0; i < ops.length; i++) {
        if (ops[i].target === target && ops[i].ends) throw closed(what);
        if (countsAsFrame(ops[i])) frames++;
        bytes += ops[i].size;
        if (ops[i].owner === owner) {
          mine += ops[i].size;
          if (isDataFrame(ops[i])) mineFrames++;
        }
      }
      if (op.op === "notifyWhenLow") {
        for (var j = 0; j < ops.length; j++) {
          if (ops[j].owner === owner && ops[j].op === "notifyWhenLow") {
            ops[j].threshold = Math.max(ops[j].threshold, op.threshold);
            return;
          }
        }
        op.owner = owner;
        op.target = target;
        ops.push(op);
        return;
      }
      if (countsAsFrame(op)) {
        if (frames >= SOCKET_OPS) throw quota("socket " + kind + " exceeds 256 operations");
        if (bytes > SOCKET_BYTES) throw quota("socket " + kind + " exceeds 1 MiB");
        if (buffered(owner) + mine > SOCKET_BYTES) throw quota("socket buffer exceeds 1 MiB");
        if (isDataFrame(op) && bufferedMessages(owner) + mineFrames >= SOCKET_OPS)
          throw quota("socket buffer exceeds 256 frames");
      }
      op.owner = owner;
      op.target = target;
      ops.push(op);
    }
    // An answer's operation goes to the host now; D7's bounds count over all its turns.
    function sendNow(owner, target, call, op) {
      var sent = call.socketSent || (call.socketSent = { ops: 0, bytes: 0, closed: [] });
      if (sent.closed.indexOf(target) >= 0) throw closed(owner.listen ? "connection" : "socket");
      if (countsAsFrame(op)) {
        if (sent.ops >= SOCKET_OPS) throw quota("socket answer exceeds 256 operations");
        if (sent.bytes + op.size > SOCKET_BYTES) throw quota("socket answer exceeds 1 MiB");
        if (buffered(owner) + op.size > SOCKET_BYTES) throw quota("socket buffer exceeds 1 MiB");
        if (isDataFrame(op) && bufferedMessages(owner) >= SOCKET_OPS)
          throw quota("socket buffer exceeds 256 frames");
        sent.ops++;
        sent.bytes += op.size;
      }
      if (op.ends) sent.closed.push(target);
      host(17, String(owner.ticket), wire(op));
    }
    // `op.wire`: a child's operation as js/src/process.js spells it.
    function wire(op) {
      return JSON.stringify(
        op.wire || {
          op: op.op,
          data: op.data,
          code: op.code,
          reason: op.reason,
          connection: op.connection,
          threshold: op.threshold,
        }
      );
    }
    function socketOwner(ticket, byMutation) {
      var owner = { ticket: ticket, state: 0 };
      function amount() {
        var n = buffered(owner),
          call = turn(owner),
          ops = call && call.socketOps;
        for (var i = 0; ops && i < ops.length; i++) if (ops[i].owner === owner) n += ops[i].size;
        return n;
      }
      // A child's handle stages through them (js/src/process.js).
      owner.stage = function (op) {
        return stage(owner, owner, op, byMutation);
      };
      owner.amount = amount;
      owner.handle = Object.freeze({
        get readyState() {
          return isOpen(owner, byMutation) ? 1 : owner.state;
        },
        get bufferedAmount() {
          return amount();
        },
        send: function (data) {
          if (typeof data === "string")
            return stage(owner, owner, { op: "text", data: data, size: utf8Length(data) }, byMutation);
          if (!(data instanceof ArrayBuffer) && !ArrayBuffer.isView(data))
            throw new TypeError("socket.send expects a string, ArrayBuffer or ArrayBufferView");
          var bytes = new Uint8Array(copyBytes(data, "socket.send"));
          stage(owner, owner, { op: "binary", data: toBase64(bytes), size: bytes.length }, byMutation);
        },
        close: function (code, reason) {
          if (code === undefined) code = 1000;
          if (reason === undefined) reason = "";
          if (code !== 1000 && (!Number.isInteger(code) || code < 3000 || code > 4999))
            throw new DOMException("invalid socket close code", "InvalidAccessError");
          if (typeof reason !== "string" || utf8Length(reason) > 123)
            throw new SyntaxError("socket close reason exceeds 123 UTF-8 bytes");
          stage(owner, owner, { op: "close", code: code, reason: reason, size: 0, ends: true }, byMutation);
        },
        notifyWhenLow: function (threshold) {
          if (threshold === undefined) threshold = 0;
          if (typeof threshold !== "number" || !Number.isInteger(threshold) || threshold < 0 || threshold > SOCKET_BYTES)
            throw new RangeError("socket.notifyWhenLow threshold must be an integer from 0 to 1048576");
          stage(owner, owner, { op: "notifyWhenLow", threshold: threshold, size: 0 }, byMutation);
        },
      });
      return owner;
    }
    // A listener (LLP 1133.005 D1): its state is the stream's (OPEN from
    // `listening`), and each connection's handle is OPEN from its
    // `connection` event to its `end`, CLOSED once the stream ends.
    function listenOwner(ticket) {
      var owner = { ticket: ticket, state: 0, listen: true, connections: new Map() };
      // The connection `id`'s handle, made at its `connection` event.
      owner.connection = function (id) {
        var c = owner.connections.get(id);
        if (c) return c;
        c = { id: id, state: 1 };
        c.handle = Object.freeze({
          get readyState() {
            return c.state;
          },
          send: function (text) {
            if (typeof text !== "string") throw new TypeError("ListenConnection.send expects a string");
            // The peer would read a line with a newline as two.
            if (text.indexOf("\n") >= 0) throw new SyntaxError("ListenConnection.send: a line has no \\n");
            stage(owner, c, { op: "line", connection: id, data: text, size: utf8Length(text) + 1 }, false);
          },
          end: function () {
            stage(owner, c, { op: "end", connection: id, size: 0, ends: true }, false);
          },
        });
        owner.connections.set(id, c);
        return c;
      };
      // The stream's end, or its answer let go: every handle is closed.
      owner.close = function () {
        owner.state = 3;
        owner.connections.forEach(function (c) {
          c.state = 3;
        });
        owner.connections.clear();
      };
      return owner;
    }
    // One message for a listener's mapper: the event and the connection
    // handle beside it (none for `listening`). `end` closes that handle.
    function listenEvent(owner, message) {
      var type = message.event,
        id = Number(message.id),
        c = type === "listening" ? null : owner.connection(id);
      if (type === "listening") {
        owner.state = 1;
        return { event: { type: type, address: message.data, port: id || 0 } };
      }
      if (type === "end") {
        c.state = 3;
        owner.connections.delete(id);
        return { event: { type: type, id: id, reason: message.data }, connection: c };
      }
      if (type === "connection") return { event: { type: type, id: id }, connection: c };
      return { event: { type: "message", id: id, data: message.data }, connection: c };
    }
    // A turn's staged operations to the host, with its answer.
    function hand(call, door) {
      // door 17: a promise-answering mutation's first answer turn, counted toward its bounds
      var ops = call.socketOps || [],
        sent = door === 17 && (call.socketSent = { ops: ops.length, bytes: 0, closed: [] });
      call.socketOps = null;
      ops.forEach(function (op) {
        if (sent) {
          sent.bytes += op.size;
          if (op.ends) sent.closed.push(op.target);
        }
        host(door || 14, String(op.owner.ticket), wire(op));
      });
    }
    return { socketOwner: socketOwner, listenOwner: listenOwner, listenEvent: listenEvent, hand: hand };
  }
  // An answer's reply as JSON (reply.js `ok`), where a list element that is plain data frozen to its leaves
  // keeps its JSON by identity and is spliced back, never walked again: a transcript's window holds its last
  // page's rows (rt1's crossing plan). Frozen plain data, no Proxy in it, can't change once its prototypes
  // are frozen, which hardening does natively; only the native runtime (its byte door) keeps anything, since
  // the web's module realm is unhardened.
  // `step(holder, key, item)` is the prelude's own replacer (its large-string capture), run as JSON would.
  var isFrozen = Object.isFrozen,
    isExtensible = Object.isExtensible,
    protoOf = Object.getPrototypeOf,
    names = Object.getOwnPropertyNames,
    ownKeys = Reflect.ownKeys,
    objectKeys = Object.keys,
    arrayIsArray = Array.isArray;
  var symbols = Object.getOwnPropertySymbols,
    describe = Object.getOwnPropertyDescriptor;
  var ObjectProto = Object.prototype,
    ArrayProto = Array.prototype,
    FunctionProto = Function.prototype;
  var fnCall = FunctionProto.call,
    rawToString = ObjectProto.toString,
    rawLookupGetter = ObjectProto.__lookupGetter__;
  var unbox = fnCall.bind(String.prototype.valueOf),
    objectTag = fnCall.bind(rawToString),
    hasOwn = Object.hasOwn || fnCall.bind(ObjectProto.hasOwnProperty),
    boundLookupGetter = typeof rawLookupGetter === "function" ? fnCall.bind(rawLookupGetter) : null;
  var toStringTag = typeof Symbol === "function" ? Symbol.toStringTag : undefined;
  var PLAIN = [ObjectProto, ArrayProto, null],
    keptJson = new WeakMap(),
    REPLY_STRING_LIMIT = 65536;
  // Every Proxy made from here on, natively (the prelude's, then the app's): a trap can answer a later read
  // differently from what the keep check saw, and no JS check tells a Proxy apart, so these are never kept.
  var proxies = new WeakSet(),
    anyProxy = false;
  if (door && typeof global.Proxy === "function")
    (function (Native) {
      // Proxies over the engine's own, so construction, calls and properties are the engine's (a Proxy with
      // no `new` throws; revocable can't be constructed), each result recorded. One difference no JS wrapper
      // avoids: Hermes reads `prototype` from an explicit new target (`Reflect.construct(Proxy, args, C)`, a
      // bound Proxy) before the trap runs, where the engine's Proxy reads nothing; a data property runs no code.
      var construct = Reflect.construct,
        apply = Reflect.apply,
        revocable = Native.revocable;
      var made = function (proxy) {
        anyProxy = true;
        proxies.add(proxy);
        return proxy;
      };
      var described = Object.getOwnPropertyDescriptor(Native, "revocable");
      described.value = new Native(revocable, {
        apply: function (fn, self, args) {
          var r = apply(fn, self, args);
          made(r.proxy);
          return r;
        },
      });
      Object.defineProperty(Native, "revocable", described);
      var tracked = new Native(Native, {
        construct: function (fn, args, target) {
          return made(construct(fn, args, target === tracked ? fn : target));
        },
      });
      Object.defineProperty(global, "Proxy", { value: tracked, writable: true, configurable: true });
    })(global.Proxy);
  // A token's JSON where a string begins (after a run of backslashes of even length: a quote inside a string
  // is escaped by an odd one), and a string or key that would read as one: U+0000 and digits, nothing else.
  var TOKEN = /((?:^|[^\\])(?:\\\\)*)"\\u0000\d+"/g,
    SPELLED = /^\u0000\d+$/;
  function frozenData(v, depth) {
    if (v === null) return true;
    if (typeof v === "string") return v.length < REPLY_STRING_LIMIT;
    if (typeof v !== "object") return typeof v !== "function"; // a function's own toJSON would be read
    // Own symbols: a wrapper's own Symbol.toPrimitive would be read (its prototype's are hardened intrinsics).
    // JSON reads an object's own names and its `toJSON`: an own one is a function (refused below), and its
    // prototypes, hardened intrinsics, have none; only a Proxy could answer differently later.
    if (depth > 64 || (anyProxy && proxies.has(v)) || !isFrozen(v) || PLAIN.indexOf(protoOf(v)) < 0 || symbols(v).length)
      return false;
    var own = names(v);
    for (var i = 0; i < own.length; i++) {
      var d = describe(v, own[i]);
      // a getter can vary (and a toJSON is a function)
      if (!("value" in d) || !frozenData(d.value, depth + 1)) return false;
    }
    return true;
  }
  // Once Object.prototype and Array.prototype are frozen, check once whether the fast
  // descriptor-free preflight invariants hold: no enumerable properties, toJSON, or
  // Symbol.toStringTag on either prototype, and `__lookupGetter__` available.
  var plainEnvState = 0; // 0 = unchecked, -1 = always false, 1 = descriptor fallback, 2 = bound helpers, 3 = direct .call
  function hasIndexProp(obj) {
    var own = names(obj);
    for (var i = 0; i < own.length; i++) {
      var c = own[i].charCodeAt(0);
      if (c >= 48 && c <= 57) return true;
    }
    return false;
  }
  function plainEnv() {
    if (plainEnvState) return plainEnvState;
    if (
      "toJSON" in ObjectProto ||
      "toJSON" in ArrayProto ||
      (toStringTag && toStringTag in ObjectProto)
    ) {
      return (plainEnvState = -1);
    }
    if (
      !boundLookupGetter ||
      objectKeys(ObjectProto).length !== 0 ||
      objectKeys(ArrayProto).length !== 0 ||
      hasIndexProp(ArrayProto) ||
      hasIndexProp(ObjectProto)
    ) {
      return (plainEnvState = 1);
    }
    return (plainEnvState =
      isFrozen(FunctionProto) &&
      FunctionProto.call === fnCall &&
      isFrozen(rawToString) &&
      isFrozen(rawLookupGetter)
        ? 3
        : 2);
  }
  function plainReplySlow(value) {
    var remaining = 250000;
    function container(v, depth, arrayItem) {
      if (depth > 64 || (anyProxy && proxies.has(v)) || (arrayItem && !isExtensible(v))) return false;
      var array = arrayIsArray(v),
        proto = protoOf(v);
      if (proto !== null && proto !== (array ? ArrayProto : ObjectProto)) return false;
      if (array && hasOwn(v, "toJSON")) return false;
      var keys = array ? null : ownKeys(v),
        length = array ? v.length : keys.length;
      remaining -= length;
      if (remaining < 0) return false;
      for (var i = 0; i < length; i++) {
        var key = array ? i : keys[i];
        if (key === "toJSON" || typeof key === "symbol") return false;
        var d = describe(v, key);
        if (!d || !("value" in d)) return false;
        var item = d.value,
          type = typeof item;
        if (type === "string" && item.length >= REPLY_STRING_LIMIT) return false;
        if (type === "function" || type === "bigint") return false;
        if (type === "object" && item !== null && !container(item, depth + 1, array)) return false;
      }
      // A box can be given a plain prototype. The symbol check above makes this brand read inert.
      return array || objectTag(v) === "[object Object]";
    }
    var type = typeof value;
    if (type === "string") return value.length < REPLY_STRING_LIMIT;
    if (type === "object") return value === null || container(value, 0, false);
    return type !== "function" && type !== "bigint";
  }
  var plainRem = 0;
  function plainObjDirect(v, depth, arrayItem) {
    if (depth > 64 || (anyProxy && proxies.has(v)) || (arrayItem && !isExtensible(v))) return false;
    var proto = protoOf(v);
    if (proto !== ObjectProto && proto !== null) return false;
    if ("toJSON" in v || (toStringTag && toStringTag in v)) return false;
    // A box can be given a plain prototype. The Symbol.toStringTag check above makes this brand read inert.
    if (rawToString.call(v) !== "[object Object]") return false;
    for (var key in v) {
      if (--plainRem < 0 || rawLookupGetter.call(v, key) !== undefined) return false;
      var item = v[key], type = typeof item;
      if (type === "string") {
        if (item.length >= REPLY_STRING_LIMIT) return false;
      } else if (type === "object") {
        if (item !== null && !(arrayIsArray(item) ? plainArrDirect(item, depth + 1, false) : plainObjDirect(item, depth + 1, false))) return false;
      } else if (type === "function" || type === "bigint") return false;
    }
    return true;
  }
  function plainArrDirect(v, depth, arrayItem) {
    if (depth > 64 || (anyProxy && proxies.has(v)) || (arrayItem && !isExtensible(v))) return false;
    var proto = protoOf(v);
    if (proto !== ArrayProto && proto !== null) return false;
    if ("toJSON" in v) return false;
    var length = v.length;
    plainRem -= length;
    if (plainRem < 0) return false;
    for (var i = 0; i < length; i++) {
      if (rawLookupGetter.call(v, i) !== undefined) return false;
      var item = v[i];
      if (item === undefined && !(i in v)) return false;
      var type = typeof item;
      if (type === "object") {
        if (item !== null && !(arrayIsArray(item) ? plainArrDirect(item, depth + 1, true) : plainObjDirect(item, depth + 1, true))) return false;
      } else if (type === "string") {
        if (item.length >= REPLY_STRING_LIMIT) return false;
      } else if (type === "function" || type === "bigint") return false;
    }
    return true;
  }
  function plainReply(value) {
    // The fallback runs the serializer's hooks once. A preflight may inspect only data descriptors.
    // Every value must be checked before writing inline. A late string can exhaust the heap.
    var env = plainEnv();
    if (env < 0) return false;
    if (env < 3) return plainReplySlow(value);
    var type = typeof value;
    if (type === "string") return value.length < REPLY_STRING_LIMIT;
    if (type === "object") {
      if (value === null) return true;
      plainRem = 250000;
      return arrayIsArray(value) ? plainArrDirect(value, 0, false) : plainObjDirect(value, 0, false);
    }
    return type !== "function" && type !== "bigint";
  }
  function keptReply(reply, step) {
    var keeps = !!door && isFrozen(Object.prototype) && isFrozen(Array.prototype);
    if (keeps && plainReply(reply.value)) return JSON.stringify(reply);
    // Every token in the text, and every string or key spelled like one, in the order JSON writes them: a
    // kept text, or null where the text stays as written.
    var texts = [],
      places = [];
    var text = JSON.stringify(reply, function (key, item) {
      var out = item,
        kept;
      if (keeps && item !== null && typeof item === "object" && Array.isArray(this)) {
        kept = keptJson.get(item);
        if (kept === undefined && frozenData(item, 0)) keptJson.set(item, (kept = JSON.stringify(item)));
      }
      if (kept !== undefined) out = "\u0000" + texts.push(kept);
      else if (step) out = step.call(this, key, item);
      if (!keeps) return out;
      // String boxes always own length, even with another prototype. Exclude Proxies before inspecting it,
      // and arrays before the lookup; neither has the String brand.
      if (out !== null && typeof out === "object" && !proxies.has(out) && !Array.isArray(out) && hasOwn(out, "length")) {
        // A boxed string: converted here, once, as JSON would (its own toString honored), so its text is known.
        var boxed = false;
        try {
          unbox(out);
          boxed = true;
        } catch (e) {
          /* not a String */
        }
        if (boxed) out = String(out);
      }
      var type = typeof out;
      if (
        out !== undefined &&
        type !== "function" &&
        type !== "symbol" &&
        key !== "" &&
        !Array.isArray(this) &&
        SPELLED.test(key)
      )
        places.push(null);
      if (kept !== undefined) places.push(kept);
      else if (type === "string" && SPELLED.test(out)) places.push(null);
      return out;
    });
    if (!texts.length) return text;
    var at = 0;
    text = text.replace(TOKEN, function (match, before) {
      var place = places[at++];
      return place === null ? match : before + place;
    });
    if (at !== places.length) throw new Error("exact: a reply's kept rows lost their places");
    return text;
  }
  // Web IDL's BufferSource: a copy of its bytes, so later writes change nothing, or null for any other value. One on a
  // SharedArrayBuffer or a resizable buffer is refused, as Web IDL refuses it where neither is allowed; a detached
  // buffer's bytes are none.
  function bufferSourceBytes(value, api) {
    var source = allowedSource(value, api);
    if (!source) return null;
    // A detached buffer can take no view; an empty source copies no bytes either way
    return source.length ? new Bytes(new Bytes(source.buffer, source.offset, source.length)) : new Bytes(0);
  }
  // `bufferSourceBytes`' buffer, any other value refused
  function copyBytes(data, api) {
    var bytes = bufferSourceBytes(data, api);
    if (!bytes) throw new TypeError(api + ": the data is not an ArrayBuffer or ArrayBufferView");
    return slot(viewSlots[0], bytes);
  }
  function isBufferSource(value, api) {
    return allowedSource(value, api) !== null;
  }
  // `value`'s buffer source (`bufferSource`), one on a SharedArrayBuffer or a resizable buffer refused
  function allowedSource(value, api) {
    var source = bufferSource(value);
    if (source && sharedLength && holds(sharedLength, source.buffer))
      throw new TypeError(api + ": data on a SharedArrayBuffer is not a BufferSource");
    if (source && bufferResizable && slot(bufferResizable, source.buffer) === true)
      throw new TypeError(api + ": data on a resizable ArrayBuffer is not a BufferSource");
    return source;
  }
  // A BufferSource's buffer, offset and length, read through its internal slots as Web IDL reads them, never through
  // a property the object is given: the engine's own getters, taken before any app code runs; null for any other value.
  // A view on an empty or detached buffer is offset 0 and length 0, found without its range getters, which throw on a
  // detached one (a DataView's do).
  function bufferSource(value) {
    // A primitive is none, found without a getter's throw (`fetch` asks this of every body)
    if (value === null || typeof value !== "object") return null;
    if (isView(value)) {
      var slots = holds(viewSlots[0], value) ? viewSlots : dataViewSlots,
        buffer = slot(slots[0], value);
      if (holds(bufferLength, buffer) && slot(bufferLength, buffer) === 0)
        return { buffer: buffer, offset: 0, length: 0 };
      return { buffer: buffer, offset: slot(slots[1], value), length: slot(slots[2], value) };
    }
    return holds(bufferLength, value) ? { buffer: value, offset: 0, length: slot(bufferLength, value) } : null;
  }
  var reflectApply = Reflect.apply,
    isView = ArrayBuffer.isView,
    Bytes = Uint8Array;
  function getterOf(proto, name) {
    var described = Object.getOwnPropertyDescriptor(proto, name);
    return described && described.get;
  }
  var viewSlots = ["buffer", "byteOffset", "byteLength"].map(function (name) {
    return getterOf(Object.getPrototypeOf(Uint8Array.prototype), name);
  });
  var dataViewSlots = ["buffer", "byteOffset", "byteLength"].map(function (name) {
    return getterOf(DataView.prototype, name);
  });
  var bufferLength = getterOf(ArrayBuffer.prototype, "byteLength"),
    bufferResizable = getterOf(ArrayBuffer.prototype, "resizable");
  var sharedLength =
    typeof SharedArrayBuffer === "function" ? getterOf(SharedArrayBuffer.prototype, "byteLength") : undefined;
  function slot(getter, value) {
    return reflectApply(getter, value, []);
  }
  // Whether `value` has the internal slot `getter` reads
  function holds(getter, value) {
    try {
      slot(getter, value);
      return true;
    } catch (e) {
      return false;
    }
  }

  var formText = global.URLSearchParams && global.URLSearchParams.prototype.toString;
  // Whether `value` is a `URLSearchParams`, by the platform's own check
  function isForm(value) {
    if (!formText || value === null || typeof value !== "object") return false;
    try {
      reflectApply(formText, value, []);
      return true;
    } catch (e) {
      return false;
    }
  }
  // Fetch's BodyInit extraction gives strings and forms a type, bytes and streams none.
  function bodyType(body, form) {
    return form
      ? "application/x-www-form-urlencoded;charset=UTF-8"
      : typeof body === "string"
        ? "text/plain;charset=UTF-8"
        : null;
  }
  function requestBody(raw, method, headers, blob) {
    if (isReadableStream(raw))
      throw new TypeError(
        "fetch: ReadableStream request bodies are unavailable; collect the bytes with new Response(body).arrayBuffer() first"
      );
    // Fetch's Request refuses a body on a GET or HEAD, an empty one too.
    if (raw != null && (method === "GET" || method === "HEAD"))
      throw new TypeError("fetch: a " + method + " request cannot have a body");
    var bf = blob && raw != null ? blob.extractBody(raw) : null;
    if (bf) {
      if (bf.type && !headers.has("content-type")) headers.set("content-type", bf.type);
      return { bytes: bf.bytes, text: "" };
    }
    // A BufferSource goes as bytes (LLP 1069.002 D4); forms use their internal list, never an app's toString.
    var bytes = bufferSourceBytes(raw, "fetch"),
      form = !bytes && isForm(raw);
    var text = bytes || raw == null ? "" : form ? reflectApply(formText, raw, []) : String(raw);
    var type = bytes || raw == null ? null : bodyType(text, form);
    if (type && !headers.has("content-type")) headers.set("content-type", type);
    return { bytes: bytes, text: text };
  }

  // A fetch's `Response` (Fetch, "Response class"): the host's replies
  // (`reply`) and an app's own, as a demo's server in the app makes one. Its
  // state is out of the app's reach, as the platform's is: properties an app
  // gives one are not a clone's. A body is read once. An app's bytes, or a
  // ReadableStream's byte chunks, are read back as UTF-8 (Fetch's "BodyInit
  // unions"): bytes and streams bring no type; a `URLSearchParams`, as
  // `application/x-www-form-urlencoded;charset=UTF-8`; any other value, its
  // string, as `text/plain;charset=UTF-8`, unless `headers` names a type. Its
  // headers take no cookie a server sets (the "response" guard); a
  // redirect's and a fetched reply's take no change ("immutable"). `to` is the
  // fetch's `exactBodyTo` path; the reply's `exactBodyTo` is `{path, bytes}`
  // once the host wrote the body there.
  function responses(blob, isNativeHost) {
    // ibex2's Headers takes Fetch's guard, through the hooks the runtime publishes for this prelude alone; a browser
    // realm's (the wasm target's module-glue.js and module-worker.js) are the platform's, which take none from data
    // code, so there they go unguarded
    var headersHooks = global.__exact_ibex2_headers_hooks;
    delete global.__exact_ibex2_headers_hooks;
    var guard = headersHooks
      ? headersHooks.guard
      : function (headers) {
          return headers;
        };
    var ownKeys = Reflect.ownKeys,
      ownDescriptor = Reflect.getOwnPropertyDescriptor;
    // The platform's own operations, taken before any app code runs, for what an app's object could answer itself; a
    // realm may lack either class
    var Headers = global.Headers,
      eachHeader = Headers && Headers.prototype.forEach,
      appendHeader = Headers && Headers.prototype.append;
    var states = new WeakMap(), collectors = new WeakMap();
    var streamRead = StreamBody && StreamBody.prototype.arrayBuffer,
      streamText = StreamBody && StreamBody.prototype.text,
      streamClone = StreamBody && StreamBody.prototype.clone;
    var streamUsed = StreamBody && Object.getOwnPropertyDescriptor(StreamBody.prototype, "bodyUsed").get;
    var streamBody = StreamBody && Object.getOwnPropertyDescriptor(StreamBody.prototype, "body").get;
    function isStreamBody(body) {
      return StreamBody && body instanceof StreamBody;
    }
    function used(s) {
      return isStreamBody(s.body) ? slot(streamUsed, s.body) : s.used;
    }
    function unusable(s) {
      return used(s) || (isStreamBody(s.body) && slot(streamLocked, slot(streamBody, s.body)));
    }
    function state(response) {
      var s = states.get(response);
      if (!s) throw new TypeError("not a Response");
      return s;
    }
    function headersOf(init, kind, keepSetCookie) {
      var headers = new Headers(init);
      if (kind === "immutable" && !keepSetCookie) {
        // Forbidden response-header names (WHATWG Fetch §2.2.2), matching Response().
        headers["delete"]("set-cookie");
        headers["delete"]("set-cookie2");
      }
      return guard(headers, kind);
    }
    // A copy of a response's headers, as Fetch copies its header list: through the platform's own iteration, never
    // an iterator an app gives the headers
    function headersCopy(headers, kind) {
      var copy = new Headers();
      reflectApply(eachHeader, headers, [
        function (value, name) {
          reflectApply(appendHeader, copy, [name, value]);
        },
      ]);
      return guard(copy, kind);
    }
    // Web IDL's `unsigned short`: ToNumber (a BigInt or a symbol refused), truncated, modulo 2^16; NaN and the
    // infinities 0
    function unsignedShort(value) {
      var n = +value;
      return isFinite(n) ? ((Math.trunc(n) % 65536) + 65536) % 65536 : 0;
    }
    // Web IDL's strings: ToString, a symbol refused
    function string(value, api) {
      if (typeof value === "symbol") throw new TypeError(api + ": a symbol is not a string");
      return String(value);
    }
    // Web IDL's `ByteString`
    function byteString(value, api) {
      var text = string(value, api);
      if (/[^\x00-\xff]/.test(text)) throw new TypeError(api + ": " + JSON.stringify(text) + " is not a ByteString");
      return text;
    }
    // Web IDL's `HeadersInit`, a sequence of pairs or a record, each part a `ByteString`: its iterator method read
    // once, a sequence's pairs converted as they are yielded, and a record's own enumerable keys in order, each key's
    // descriptor read just before its value. Whether they are headers is checked only as they are filled in (Fetch's
    // "fill").
    function headersInitOf(value, api) {
      if (value === undefined) return [];
      if (!isObject(value)) throw new TypeError(api + ": the headers are no sequence or record");
      var method = iteratorOf(value, api);
      if (method) {
        return sequenceOf(
          value,
          method,
          function (pair) {
            var parts = isObject(pair) ? iteratorOf(pair, api) : undefined;
            if (!parts) throw new TypeError(api + ": a header is no sequence of a name and a value");
            return sequenceOf(
              pair,
              parts,
              function (part) {
                return byteString(part, api);
              },
              api
            );
          },
          api
        );
      }
      var pairs = [];
      ownKeys(value).forEach(function (key) {
        var described = ownDescriptor(value, key);
        if (described && described.enumerable) pairs.push([byteString(key, api), byteString(value[key], api)]);
      });
      return pairs;
    }
    function isObject(value) {
      return value !== null && (typeof value === "object" || typeof value === "function");
    }
    // Web IDL's GetMethod for `Symbol.iterator`: the method, read once, or undefined for none
    function iteratorOf(value, api) {
      var method = value[Symbol.iterator];
      if (method === undefined || method === null) return undefined;
      if (typeof method !== "function") throw new TypeError(api + ": an iterator method is not a function");
      return method;
    }
    // Web IDL's sequence from an iterable and its `method`: `next` read once, both called as they are, never through a
    // `call` the app gives them, and each value converted as it is yielded
    // (https://webidl.spec.whatwg.org/#create-sequence-from-iterable)
    function sequenceOf(value, method, convert, api) {
      var iterator = reflectApply(method, value, []),
        list = [];
      if (!isObject(iterator)) throw new TypeError(api + ": an iterator is not an object");
      var next = iterator.next;
      for (;;) {
        var step = reflectApply(next, iterator, []);
        if (!isObject(step)) throw new TypeError(api + ": an iterator result is not an object");
        if (step.done) return list;
        list.push(convert(step.value));
      }
    }
    // A `ResponseInit` as Web IDL converts the dictionary: nothing, or an object whose members are each read and
    // converted in turn, in its order (`headers`, `status`, `statusText`)
    function initOf(init, api) {
      if (init != null && !isObject(init)) throw new TypeError(api + ": the init is not a dictionary");
      var given = init == null ? {} : init;
      var headers = headersInitOf(given.headers, api),
        asked = given.status;
      var status = asked === undefined ? 200 : unsignedShort(asked),
        statusText = given.statusText;
      return {
        headers: headers,
        status: status,
        statusText: statusText === undefined ? "" : byteString(statusText, api),
      };
    }
    // Fetch's "initialize a response": the extracted body and the type it brings
    function initialized(source, type, options, api) {
      var status = options.status,
        statusText = options.statusText,
        headers = new Headers();
      if (status < 200 || status > 599)
        throw new RangeError(api + ": the status must be from 200 to 599, not " + status);
      // A reason phrase: tabs, spaces, visible ASCII and bytes from 0x80 (RFC 9112 §4)
      if (/[^\t\x20-\x7e\x80-\xff]/.test(statusText))
        throw new TypeError(api + ": the statusText " + JSON.stringify(statusText) + " is not a reason phrase");
      options.headers.forEach(function (pair) {
        if (pair.length !== 2) throw new TypeError(api + ": a header is a name and a value");
        headers.append(pair[0], pair[1]);
      });
      headers["delete"]("set-cookie");
      headers["delete"]("set-cookie2");
      guard(headers, "response");
      if (source !== null && (status === 204 || status === 205 || status === 304))
        throw new TypeError(api + ": a " + status + " has no body");
      if (type && !headers.has("content-type")) headers.set("content-type", type);
      return {
        status: status,
        statusText: statusText,
        headers: headers,
        guard: "response",
        body: source === null ? null : typeof source === "string" ? new TextEncoder().encode(source) : source,
        used: false,
        exactBodyTo: null,
      };
    }
    function made(fields) {
      var response = Object.create(Response.prototype);
      states.set(response, fields);
      return response;
    }
    // Web IDL converts the body first (bytes, a stream or a `URLSearchParams` kept as it is, any other value made a
    // string), then the init; Fetch extracts the body after both
    function Response(body, init) {
      if (!new.target) throw new TypeError("Response must be constructed with new");
      var api = "new Response()",
        bf = blob && body != null ? blob.extractBody(body) : null,
        form = !bf && isForm(body),
        stream = !bf && isReadableStream(body);
      var kept = bf || body == null || form || stream || isBufferSource(body, api) ? body : string(body, api),
        options = initOf(init, api);
      var source = bf
        ? bf.bytes
        : kept == null
          ? null
          : stream
            ? new StreamBody(kept)
            : form
              ? reflectApply(formText, kept, [])
              : typeof kept === "string"
                ? kept
                : bufferSourceBytes(kept, api);
      var type = bf ? bf.type : bodyType(kept, form);
      states.set(this, initialized(source, type, options, api));
    }
    ["status", "statusText", "headers", "exactBodyTo"].forEach(function (name) {
      Object.defineProperty(Response.prototype, name, {
        get: function () {
          return state(this)[name];
        },
        enumerable: true,
        configurable: true,
      });
    });
    Object.defineProperty(Response.prototype, "ok", {
      get: function () {
        var status = state(this).status;
        return status >= 200 && status < 300;
      },
      enumerable: true,
      configurable: true,
    });
    Object.defineProperty(Response.prototype, "bodyUsed", {
      get: function () {
        var s = state(this);
        return s.body !== null && used(s);
      },
      enumerable: true,
      configurable: true,
    });
    Object.defineProperty(Response.prototype, "body", {
      get: function () {
        var s = state(this);
        if (s.body === null) return null;
        if (isStreamBody(s.body)) return slot(streamBody, s.body);
        if (s.deadStream !== undefined) return s.deadStream;
        if (!ReadableStreamCtor || !StreamBody) return null;
        if (s.used) {
          var dead = new ReadableStreamCtor({
            start: function (controller) {
              controller.close();
            },
          });
          if (streamCancel) {
            var settled = reflectApply(streamCancel, dead, []);
            if (settled && settled.catch) settled.catch(function () {});
          }
          if (streamGetReader) reflectApply(streamGetReader, dead, []);
          s.deadStream = dead;
          return dead;
        }
        var source = s.body;
        var stream = new ReadableStreamCtor({
          pull: function (controller) {
            var bytes = new Bytes(bodyBuffer(source, "Response.body"));
            if (bytes.byteLength > 0) controller.enqueue(bytes);
            controller.close();
          },
        });
        s.body = new StreamBody(stream);
        return slot(streamBody, s.body);
      },
      enumerable: true,
      configurable: true,
    });
    // Fetch's "consume body": a body is read once; none reads as empty, as often as asked. An app's body is bytes or a
    // stream; a host reply's is UTF-8 text, bytes, or both in the browser's envelope. `read` makes the
    // reader's value from it, and the promise is resolved with that value alone: the body held stays out of reach. As
    // Fetch consumes one, a body is marked read now and read in a later turn, and none is read now, so its promise is
    // settled already, rejected if `read` throws.
    var none = new Uint8Array(0);
    function consumed(response, read, asText) {
      var body;
      try {
        var s = state(response);
        if (s.body === null) return Promise.resolve(read(none));
        if (unusable(s)) throw new TypeError("the body is locked or was read already");
        if (isStreamBody(s.body)) {
          var collect = collectors.get(slot(streamBody, s.body));
          if (collect) {
            collect();
            if (asText) return reflectApply(streamText, s.body, []).then(function (text) { return read({ text: text }); });
          }
          return reflectApply(streamRead, s.body, []).then(function (bytes) {
            return read(new Uint8Array(bytes));
          });
        }
        s.used = true;
        body = s.body;
        // Release the body payload once claimed so large response strings/buffers
        // do not stay pinned by Response state while the parsed result is processed;
        // keep a non-null sentinel so `bodyUsed`, `body`, and `clone` stay exact.
        s.body = true;
      } catch (e) {
        return Promise.reject(e);
      }
      return Promise.resolve().then(function () {
        return read(body);
      });
    }
    var encoder = new TextEncoder(),
      decoder = new TextDecoder(),
      encode = encoder.encode.bind(encoder),
      decode = decoder.decode.bind(decoder);
    function bodyBuffer(body, api) {
      if (typeof body === "string") return slot(viewSlots[0], encode(body));
      if (body instanceof Bytes) return copyBytes(body, api);
      if (body.base64 !== undefined) return fromBase64(body.base64).buffer;
      return copyBytes(body.bytes, api);
    }
    Response.prototype.arrayBuffer = function () {
      return consumed(this, function (body) {
        return bodyBuffer(body, "Response.arrayBuffer()");
      });
    };
    Response.prototype.bytes = function () {
      return consumed(this, function (body) {
        return new Bytes(bodyBuffer(body, "Response.bytes()"));
      });
    };
    Response.prototype.blob = function () {
      var s;
      try {
        s = state(this);
      } catch (e) {
        return Promise.reject(e);
      }
      var type = (s.headers.get("content-type") || "").trim();
      return consumed(this, function (body) {
        return new global.Blob([bodyBuffer(body, "Response.blob()")], { type: type });
      });
    };
    // Fetch's UTF-8 decode drops a leading byte order mark (RFC 3629 §6). Byte readers keep it.
    function decoded(body) {
      if (body instanceof Bytes) return decode(body);
      if (typeof body !== "string" && body.base64 === undefined) {
        // Clones share the host body. Decode and strip its BOM once.
        if (body.text === undefined) body.text = decode(body.bytes);
        return body.text;
      }
      var text = typeof body === "string" ? body : body.text;
      return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
    }
    Response.prototype.text = function () {
      return consumed(this, decoded, true);
    };
    // Parsed as the body is read, as Fetch's "package data" does, not in a turn after
    Response.prototype.json = function () {
      return consumed(this, function (body) {
        return JSON.parse(decoded(body));
      }, true);
    };
    Response.prototype.clone = function () {
      var s = state(this);
      if (s.body !== null && unusable(s))
        throw new TypeError("Response.clone(): the body is locked or was read already");
      var body = isStreamBody(s.body) ? reflectApply(streamClone, s.body, []) : s.body;
      return made({
        status: s.status,
        statusText: s.statusText,
        headers: headersCopy(s.headers, s.guard),
        guard: s.guard,
        body: body,
        used: false,
        exactBodyTo: s.exactBodyTo,
      });
    };
    // The init converted before the data is serialized, as Web IDL converts the arguments first
    Response.json = function (data, init) {
      var api = "Response.json()",
        options = initOf(init, api),
        text = JSON.stringify(data);
      if (text === undefined) throw new TypeError(api + ": the data has no JSON");
      return made(initialized(text, "application/json", options, api));
    };
    // Both arguments converted, then the URL parsed, then the status checked. The URL is absolute: data code has no
    // document to resolve a relative one against.
    Response.redirect = function (url, status) {
      var api = "Response.redirect()",
        given = string(url, api),
        code = status === undefined ? 302 : unsignedShort(status);
      var location = new global.URL(given).href;
      if ([301, 302, 303, 307, 308].indexOf(code) < 0)
        throw new RangeError(api + ": the status must be 301, 302, 303, 307 or 308, not " + code);
      return made({
        status: code,
        statusText: "",
        headers: headersOf([["location", location]], "immutable"),
        body: null,
        used: false,
        exactBodyTo: null,
        guard: "immutable",
      });
    };
    function hostBody(r, text) {
      if (r.body !== undefined || text === undefined) return { base64: r.bodyBase64 || "", text: r.body || "" };
      return r.bodySize === undefined ? text : { bytes: new Bytes(bytesFromHost(r.bodySize)), text: undefined };
    }
    // Fetch has a null body for HEAD, 204, 205 and 304 (RFC 9110 §§9.3.2, 15.3.5, 15.3.6 and 15.4.5).
    function reply(r, to, head, text, readable) {
      var written = to === undefined ? undefined : bodyWritten(r),
        empty = head || r.status === 204 || r.status === 205 || r.status === 304,
        keepCookies = !isNativeHost || isNativeHost();
      // Only an untouched host stream can batch: a sibling of a tee may be waiting for one byte.
      if (readable) collectors.set(readable.stream, readable.collect);
      return made({
        status: r.status,
        statusText: "",
        headers: headersOf(r.headers, "immutable", keepCookies),
        guard: "immutable",
        used: false,
        body: empty ? null : readable ? new StreamBody(readable.stream) : hostBody(r, text),
        exactBodyTo: written === undefined ? null : { path: to, bytes: written },
      });
    }
    return {
      Response: Response,
      reply: reply,
      headers: function (pairs) {
        return headersOf(pairs, "immutable", !isNativeHost || isNativeHost());
      },
    };
  }
  function FetchError(f) {
    Object.defineProperties(this, {
      name: { value: "FetchError", configurable: true },
      message: { value: String(f.message), configurable: true },
      kind: { value: String(f.kind), configurable: true },
    });
  }
  FetchError.prototype = Object.create(Error.prototype);
  function cacheMode(init) {
    var raw = init ? init.cache : undefined,
      mode = raw === undefined ? "default" : String(raw);
    if (["default", "no-store", "reload", "no-cache", "force-cache", "only-if-cached"].indexOf(mode) < 0)
      throw new TypeError("cache must be default, no-store, reload, no-cache, force-cache or only-if-cached");
    return raw === undefined ? undefined : mode;
  }
  global.__exact_binary = Object.freeze({
    requestBody: requestBody,
    sendRequest: sendRequest,
    keptReply: keptReply,
    replyStringLimit: REPLY_STRING_LIMIT,
    responses: responses,
    bytesFromHost: bytesFromHost,
    copyBytes: copyBytes,
    fileRefusal: fileRefusal,
    cacheMode: cacheMode,
    prefetch: function (init, read) {
      var value = init ? init.exactPrefetch : undefined;
      if (value !== undefined && value !== true && value !== false)
        throw new TypeError("exactPrefetch is true or false");
      if (value && !read) throw new TypeError("exactPrefetch requires a plain HTTP read");
      return value;
    },
    preload: function (init) {
      var name = init ? init.exactPreload : undefined;
      if (name !== undefined && (typeof name !== "string" || !/^[a-z][a-z0-9-]*$/.test(name)))
        throw new TypeError("exactPreload must match ^[a-z][a-z0-9-]*$");
      return name;
    },
    FetchError: FetchError,
    toBase64: toBase64,
    utf8Length: utf8Length,
    messageData: messageData,
    messageEvent: function (m) {
      if (m.event === "bufferedamountlow")
        return {
          type: "bufferedamountlow",
          data: "",
          lastEventId: "",
          coalesced: 0,
          protocol: m.protocol,
          bufferedAmount: Number(m.data) || 0,
        };
      return {
        type: m.event || "message",
        data: messageData(m),
        lastEventId: m.id,
        coalesced: m.coalesced,
        protocol: m.protocol,
      };
    },
    gateDecode: door ? gateDecode : undefined,
    longPollOf: longPollOf,
    uploadOf: uploadOf,
    idleRefusal: idleRefusal,
    streamOpenOf: streamOpenOf,
    socketProtocols: socketProtocols,
    uploadEvent: uploadEvent,
    presence: presence,
    sockets: sockets,
  });
})(globalThis);

// `captureCanvas(surface, path, type, quality)` (LLP 1056 D9, as amended for
// #188 and #504): the host that keeps the one mounted 2D canvas of `surface`
// writes what it has drawn at `path`, an `app:/` file under `fs.write`,
// encoded as `toBlob` would encode it (`type` and `quality` are its; a type
// the host's system encoder does not write is a PNG), and answers `{path,
// width, height, scale, type}`; a refusal rejects with a DOMException by name
// (runner/src/canvas_capture.rs). It is a request to `exact-canvas:`, made
// with the prelude's `fetch`, which the runner turns into the host's work.
(function (global) {
  "use strict";
  global.captureCanvas = function captureCanvas(surface, path, type, quality) {
    if (typeof surface !== "string" || typeof path !== "string") return Promise.reject(new TypeError("captureCanvas(surface, path, type, quality): a surface name and an app:/ path"));
    var body = { surface: surface, path: path };
    if (type !== undefined) body.type = String(type);
    if (typeof quality === "number") body.quality = quality;
    return global.fetch("exact-canvas:", { method: "POST", body: JSON.stringify(body), exactIndependentHttp: { maxResponseBytes: 65536 } })
      .then(function (r) {
        return r.json().then(function (j) {
          if (r.status === 200) return { path: j.path, width: j.width, height: j.height, scale: j.scale, type: j.type };
          throw new DOMException("captureCanvas: " + j.message, j.name);
        });
      });
  };
})(globalThis);
