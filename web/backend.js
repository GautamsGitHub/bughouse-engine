// Runs the engine inside the page: the browser build's replacement for the local server.
// `web/build.py` puts this script and the WebAssembly (`WASM_GZIP_BASE64`) into ui/index.html, whose
// `api()` calls `localApi` when it exists. See src/web.rs for the two instances and their messages.

// Starts one instance. Also used inside the worker, so it must not refer to anything outside it.
async function startEngine(module, post) {
  let memory;
  const bytes = (ptr, len) => new Uint8Array(memory.buffer, ptr, len);
  const text = (ptr, len) => new TextDecoder().decode(bytes(ptr, len));
  // The few system calls that Rust's standard library makes.
  const wasi = {
    clock_time_get(id, precision, out) {
      const ms = id === 0 ? Date.now() : performance.now();
      new DataView(memory.buffer).setBigUint64(out, BigInt(Math.round(ms * 1e6)), true);
      return 0;
    },
    environ_sizes_get(count, size) {
      const view = new DataView(memory.buffer);
      view.setUint32(count, 0, true); view.setUint32(size, 0, true);
      return 0;
    },
    environ_get: () => 0,
    // Panic messages.
    fd_write(fd, parts, count, written) {
      const view = new DataView(memory.buffer);
      let out = "", total = 0;
      for (let i = 0; i < count; i++) {
        const len = view.getUint32(parts + 8 * i + 4, true);
        out += text(view.getUint32(parts + 8 * i, true), len);
        total += len;
      }
      view.setUint32(written, total, true);
      console.error(out);
      return 0;
    },
    poll_oneoff: () => 52,   // "not supported": nothing sleeps with one thread
    proc_exit(code) { throw new Error("engine exited with " + code); },
  };
  const instance = await WebAssembly.instantiate(module, {
    wasi_snapshot_preview1: wasi,
    env: { post: (ptr, len) => post(text(ptr, len)) },
  });
  const wasm = instance.exports;
  memory = wasm.memory;
  // Calls an export with text as its input.
  const call = (name, input = "", ...args) => {
    const data = new TextEncoder().encode(input);
    const ptr = wasm.input(data.length);
    bytes(ptr, data.length).set(data);
    return wasm[name](...args);
  };
  const ask = (name, input) => { const ptr = call(name, input); return text(ptr, wasm.output_len()); };
  return { wasm, call, ask };
}

// The worker: gets the module first, then tasks.
function engineWorker() {
  let engine;
  onmessage = async ({ data }) => {
    if (data.module) {
      engine = startEngine(data.module, line => postMessage(line));
      (await engine).wasm.engine_init();
      return;
    }
    (await engine).call("engine_run", data.task, Math.max(0, Date.now() - data.sent));
    postMessage("done");
  };
}

const localApi = (() => {
  const workerUrl = URL.createObjectURL(new Blob([`${startEngine}\n(${engineWorker})();`], { type: "text/javascript" }));
  let module, page, worker, timer;
  let busy = false, generation = -1;

  const ready = (async () => {
    const packed = Uint8Array.from(atob(WASM_GZIP_BASE64), c => c.charCodeAt(0));
    const stream = new Blob([packed]).stream().pipeThrough(new DecompressionStream("gzip"));
    module = await WebAssembly.compile(await new Response(stream).arrayBuffer());
    page = await startEngine(module, () => {});
    startWorker();
  })();

  function startWorker() {
    if (worker) worker.terminate();
    busy = false;
    worker = new Worker(workerUrl);
    worker.onmessage = ({ data }) => onLine(data);
    worker.onerror = e => { console.error("engine worker:", e.message); window.engineFailed = true; };
    worker.postMessage({ module });
  }

  function onLine(line) {
    if (line === "done") { busy = false; return; }
    if (page.wasm.page_generation() !== generation) return;   // for an older position
    const decided = line.match(/^decide (\S+)( .*)$/);
    if (!decided) page.call("page_event", line);
    // Moves for "Move now" are already `ready` in the page's instance.
    else if (decided[1] !== "request") {
      const play = () => { page.call("page_event", "play" + decided[2]); sync(); };
      if (decided[1] === "0") play(); else timer = setTimeout(play, +decided[1]);
    }
    sync();
  }

  // Gives the worker its next task if the position or the clocks have changed.
  function sync() {
    const now = page.wasm.page_generation();
    if (now === generation) return;
    generation = now;
    clearTimeout(timer);
    if (busy) startWorker();   // the only way to stop a search
    const task = page.ask("page_task");
    if (!task) return;
    busy = true;
    worker.postMessage({ task, sent: Date.now() });
  }

  return async path => {
    await ready;
    const state = page.ask("page_request", path);
    sync();
    return JSON.parse(state);
  };
})();
