/* DEBUG-ONLY observation layer, loaded after bootstrap and before a source.
 * This is not a security boundary or a compatibility implementation. Facades
 * have different identities; Promise observers add jobs and can change the
 * unhandled-rejection observation. A source can tamper with diagnostic inputs.
 * Explicit globalThis.foo / `foo in globalThis` can be observed. Bare missing
 * global identifiers (including typeof missingName) cannot be traced without
 * rewriting the source; absent globals are deliberately NOT installed.
 */
'use strict';
(() => {
  const root = globalThis;
  const emit = typeof root.__hostDiagnostic === 'function' ? root.__hostDiagnostic : null;
  try { delete root.__hostDiagnostic; } catch (_) {}
  const apply = Reflect.apply;
  const get = Reflect.get;
  const has = Reflect.has;
  const ownKeys = Reflect.ownKeys;
  const descriptor = Object.getOwnPropertyDescriptor;
  const define = Object.defineProperty;
  const freeze = Object.freeze;
  const keys = Object.keys;
  const stringify = JSON.stringify.bind(JSON);
  const parse = JSON.parse.bind(JSON);
  const promiseThen = Promise.prototype.then;
  const arrayIsArray = Array.isArray;
  const MAX_EVENTS = 512, MAX_EVENT_BYTES = 2048, MAX_TOTAL_BYTES = 256 * 1024;
  const events = [];
  const pending = new Map();
  const facades = new WeakMap();
  const originals = new WeakMap();
  let sequence = 0, invocation = 0, bytes = 0, recording = false;
  let truncated = false, dropped = 0;
  let emitted = 0, emittedBytes = 0;

  function stream(encoded) {
    const size = utf8Bytes(encoded);
    if (!emit || emitted >= MAX_EVENTS || size > MAX_EVENT_BYTES || emittedBytes + size > MAX_TOTAL_BYTES) return;
    emitted++; emittedBytes += size;
    try { emit(encoded); } catch (_) {}
  }

  function utf8Bytes(text) {
    let count = 0;
    for (let i = 0; i < text.length; i++) {
      const c = text.charCodeAt(i);
      if (c < 0x80) count++;
      else if (c < 0x800) count += 2;
      else if (c >= 0xd800 && c <= 0xdbff && i + 1 < text.length &&
               text.charCodeAt(i + 1) >= 0xdc00 && text.charCodeAt(i + 1) <= 0xdfff) { count += 4; i++; }
      else count += 3;
    }
    return count;
  }
  function clip(text, limit) {
    text = String(text);
    if (utf8Bytes(text) <= limit) return text;
    let end = Math.min(text.length, limit);
    while (end && utf8Bytes(text.slice(0, end)) > limit) end--;
    if (end && text.charCodeAt(end - 1) >= 0xd800 && text.charCodeAt(end - 1) <= 0xdbff) end--;
    return text.slice(0, end) + '…';
  }
  function summary(value) {
    const type = value === null ? 'null' : typeof value;
    if (type === 'string') return {type, length:value.length};
    if (type !== 'object' && type !== 'function') return {type};
    const result = {type:arrayIsArray(value) ? 'array' : type};
    // Descriptors avoid invoking arbitrary length getters during observation.
    try {
      const d = descriptor(value, 'length');
      if (d && typeof d.value === 'number') result.length = d.value;
      result.keys = keys(value).slice(0, 24).map(key => clip(key, 80));
    } catch (_) { result.uninspectable = true; }
    return result;
  }
  function argumentSummaries(args) {
    const result = [];
    for (let i = 0; i < Math.min(args.length, 12); i++) result.push(summary(args[i]));
    return {length:args.length, items:result};
  }
  function errorMessage(error) {
    try { return clip(error && error.message !== undefined ? error.message : String(error), 1200); }
    catch (_) { return '[unreadable thrown value]'; }
  }
  function put(type, data) {
    let item = {sequence:++sequence, type:clip(type, 96), data};
    let encoded;
    try { encoded = stringify(item); } catch (_) { encoded = stringify({sequence:item.sequence,type:item.type,data:{unserializable:true}}); }
    if (utf8Bytes(encoded) > MAX_EVENT_BYTES) {
      item = {sequence:item.sequence,type:item.type,data:{truncated:true,preview:clip(encoded, 400)}};
      encoded = stringify(item);
    }
    const size = utf8Bytes(encoded);
    // Reserve room for one terminal truncation marker.
    if (events.length >= MAX_EVENTS - 1 || bytes + size > MAX_TOTAL_BYTES - MAX_EVENT_BYTES) {
      dropped++;
      if (!truncated) {
        truncated = true;
        const marker = stringify({sequence:++sequence,type:'diagnostics.truncated',data:{maxEvents:MAX_EVENTS,maxEventBytes:MAX_EVENT_BYTES,maxTotalBytes:MAX_TOTAL_BYTES}});
        events.push(marker); bytes += utf8Bytes(marker);
        stream(marker);
      }
      return;
    }
    events.push(encoded); bytes += size;
    stream(encoded);
  }
  function record(type, data) {
    if (recording) return;
    recording = true;
    try { put(type, data); } catch (_) { dropped++; } finally { recording = false; }
  }

  function protocolManifest(value) {
    const out = {fields:[], sources:{}};
    if (!value || typeof value !== 'object') return {invalid:summary(value)};
    // Whitelist protocol fields. Never serialize rawScript, configuration or
    // arbitrary extension fields (which may hold credentials).
    try {
      out.fields = keys(value).slice(0, 24).map(key => clip(key, 80));
      const sources = value.sources;
      if (!sources || typeof sources !== 'object') return out;
      for (const key of keys(sources).slice(0, 32)) {
        const source = sources[key];
        if (!source || typeof source !== 'object') continue;
        const entry = {fields:keys(source).slice(0, 24).map(key => clip(key, 80))};
        if (typeof source.name === 'string') entry.name = clip(source.name, 120);
        for (const field of ['actions', 'qualitys']) {
          if (arrayIsArray(source[field])) entry[field] = source[field].filter(v => typeof v === 'string').slice(0, 32).map(v => clip(v, 80));
        }
        out.sources[clip(key, 80)] = entry;
      }
    } catch (_) { out.uninspectable = true; }
    return out;
  }
  function observePromise(value, path, id) {
    if (!value || (typeof value !== 'object' && typeof value !== 'function')) return;
    // Call the captured native then directly: do not access a source-controlled
    // `.then` getter or replace the original Promise returned to the caller.
    try {
      apply(promiseThen, value, [
        result => { if (id) pending.delete(id); record('promise.fulfilled',{path,id,result:summary(result)}); },
        error => { if (id) pending.delete(id); record('promise.rejected',{path,id,message:errorMessage(error)}); },
      ]);
      return true;
    } catch (_) { return false; }
  }
  function requestHandler(handler) {
    if (typeof handler !== 'function') return handler;
    return new Proxy(handler, {
      apply(target, thisArg, args) {
        const id = ++invocation;
        pending.set(id, {id,path:'lx.requestHandler',state:'running'});
        record('handler.begin',{id,path:'lx.requestHandler',args:argumentSummaries(args)});
        try {
          const result = apply(target, thisArg, args);
          record('handler.return',{id,path:'lx.requestHandler',result:summary(result)});
          if (observePromise(result,'lx.requestHandler',id)) pending.set(id,{id,path:'lx.requestHandler',state:'promise.pending'});
          else pending.delete(id);
          return result;
        } catch (error) {
          pending.delete(id); record('handler.throw',{id,path:'lx.requestHandler',message:errorMessage(error)}); throw error;
        }
      },
    });
  }
  function wrap(value, path) {
    if (!value || (typeof value !== 'object' && typeof value !== 'function')) return value;
    if (facades.has(value)) return facades.get(value);
    if (typeof value === 'function') {
      const fn = new Proxy(value, {
        get(target,key,receiver) {
          const childPath = path + '.' + String(key);
          try {
            const result = get(target,key,receiver);
            record(result === undefined && !has(target,key) ? 'api.missing' : 'api.get',{path:childPath,result:summary(result)});
            // Return the exact property: frozen function properties must keep
            // their identity to satisfy the original function's invariants.
            return result;
          } catch (error) { record('api.get.throw',{path:childPath,message:errorMessage(error)}); throw error; }
        },
        has(target,key) {
          const exists = has(target,key); record('api.has',{path:path+'.'+String(key),exists}); return exists;
        },
        apply(target, thisArg, args) {
          record('api.call',{path,args:argumentSummaries(args)});
          let callArgs = args;
          if (path === 'lx.send' && args[0] === 'inited') record('lx.inited',protocolManifest(args[1]));
          if (path === 'lx.on' && args[0] === 'request' && typeof args[1] === 'function') {
            callArgs = args.slice(); callArgs[1] = requestHandler(args[1]);
          }
          try {
            // Receiver facades stand for their original objects. Preserve all
            // other explicit receivers rather than binding every API method.
            const receiver = thisArg && originals.has(thisArg) ? originals.get(thisArg) : thisArg;
            const result = apply(target, receiver, callArgs);
            record('api.return',{path,result:summary(result)});
            observePromise(result,path);
            return result;
          } catch (error) { record('api.throw',{path,message:errorMessage(error)}); throw error; }
        },
      });
      facades.set(value,fn); originals.set(fn,value); return fn;
    }
    // Never Proxy a frozen lx/utils object directly: returning wrapped values
    // for its non-configurable read-only properties violates Proxy invariants.
    const facade = new Proxy(arrayIsArray(value) ? [] : {}, {
      get(_, key) {
        const childPath = path + '.' + String(key);
        let result;
        try { result = get(value,key,value); }
        catch (error) { record('api.get.throw',{path:childPath,message:errorMessage(error)}); throw error; }
        const data = {path:childPath,result:summary(result)};
        if (path === 'lx' && (key === 'env' || key === 'version')) data.value = result;
        record(result === undefined && !has(value,key) ? 'api.missing' : 'api.get',data);
        return wrap(result,childPath);
      },
      has(_,key) { const exists = has(value,key); record('api.has',{path:path+'.'+String(key),exists}); return exists; },
      ownKeys() { return ownKeys(value); },
      getOwnPropertyDescriptor(_,key) {
        const d = descriptor(value,key);
        if (!d) return undefined;
        if (arrayIsArray(value) && key === 'length') return {value:value.length,writable:true,enumerable:false,configurable:false};
        if ('value' in d) return {value:wrap(d.value,path+'.'+String(key)),writable:false,enumerable:!!d.enumerable,configurable:true};
        return {get:wrap(d.get,path+'.'+String(key)+'.getter'),set:wrap(d.set,path+'.'+String(key)+'.setter'),enumerable:!!d.enumerable,configurable:true};
      },
      set() { return false; },
      defineProperty() { return false; },
      deleteProperty() { return false; },
    });
    facades.set(value,facade); originals.set(facade,value); return facade;
  }

  for (const name of ['lx','auralis']) {
    const d = descriptor(root,name);
    if (d && 'value' in d && d.writable) root[name] = wrap(d.value,name);
  }
  const originalConsole = root.console;
  if (originalConsole) {
    const diagnosticConsole = {};
    for (const level of ['log','info','warn','error','debug','group','groupEnd','time','timeEnd']) {
      const fn = originalConsole[level];
      diagnosticConsole[level] = (...args) => {
        // Console strings / thrown messages are intentionally local debug
        // evidence and can contain secrets. Never publish this log unreviewed.
        record('console.'+level,{messages:args.slice(0,12).map(v => typeof v === 'string' ? clip(v,1200) : v instanceof Error ? errorMessage(v) : summary(v))});
        if (typeof fn === 'function') return apply(fn,originalConsole,args);
      };
    }
    root.console = freeze(diagnosticConsole);
  }

  const watchedGlobals = new Set(['navigator','window','document','process','require','Buffer','fetch','atob','btoa','TextEncoder','TextDecoder','crypto','location','performance','self','global']);
  for (const name of watchedGlobals) {
    const d = descriptor(root,name);
    if (!d || !d.configurable || !('value' in d)) continue;
    let value = d.value;
    define(root,name,{
      configurable:d.configurable, enumerable:d.enumerable,
      get() { record('global.get',{path:name,result:summary(value)}); return value; },
      ...(d.writable ? {set(next) { value = next; }} : {}),
    });
  }
  const globalFacade = new Proxy(root,{
    get(target,key,receiver) {
      const result = get(target,key,receiver);
      record(has(target,key) ? 'global.explicitGet' : 'global.missing',{path:String(key),result:summary(result)});
      return result;
    },
    has(target,key) {
      const exists = has(target,key);
      record('global.has',{path:String(key),exists});
      return exists;
    },
  });
  // Keep a non-enumerable non-writable handle to the diagnostic collector.
  // The source is untrusted: events are observations, not authenticated facts.
  define(root,'__auralisDiagnostics',{configurable:false,enumerable:false,writable:false,value:freeze({
    record, mark:record,
    drain() {
      const result = {events:events.map(text => parse(text)),pendingRequests:[...pending.values()],truncated,dropped};
      events.length = 0; bytes = 0; return result;
    },
  })});
  const globalDescriptor = descriptor(root,'globalThis');
  if (globalDescriptor && globalDescriptor.writable) root.globalThis = globalFacade;
  record('diagnostics.ready',{version:1,observationMayPerturb:true,missingBareGlobalsObservable:false});
})();
