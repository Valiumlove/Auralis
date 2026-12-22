/* Auralis worker bridge: no require, process, filesystem, DOM, or player API. */
'use strict';
globalThis.__auralis = (() => {
  const handlers = new Map();
  const timers = new Map();
  const requests = [];
  let nextTimer = 1, requestCount = 0;
  let kind, header, sourceText, initialized, nativeSource, status = 'pending', value, error;
  const names = Object.freeze({request:'request',inited:'inited',updateAlert:'updateAlert',showConfigView:'showConfigView'});
  const fail = e => { status = 'error'; error = e == null ? 'Source execution failed or resource limit exceeded' : String(e && e.message || e).slice(0, 1024); };
  const finish = result => {
    try {
      const text = JSON.stringify(result === undefined ? null : result);
      if (typeof text!=='string') throw new Error('Source result is not JSON-compatible');
      if (text.length > 2 * 1024 * 1024) throw new Error('Source result exceeds 2 MiB');
      value = JSON.parse(text); status = 'done';
    } catch(e) { fail(e); }
  };
  const setTimer = (fn, delay, args, repeat) => {
    if (typeof fn !== 'function') throw new Error('String timers are not supported');
    if (timers.size >= 64) throw new Error('Source timer limit exceeded');
    const id = nextTimer++;
    timers.set(id, {fn,at:Date.now()+Math.max(0,Number(delay)||0),args,repeat});
    return id;
  };
  globalThis.setTimeout = (fn, delay, ...args) => setTimer(fn,delay,args,0);
  globalThis.clearTimeout = id => timers.delete(id);
  globalThis.setInterval = (fn, delay, ...args) => setTimer(fn,delay,args,Math.max(10,Number(delay)||10));
  globalThis.clearInterval = globalThis.clearTimeout;
  const noop = () => {};
  globalThis.console = Object.freeze({log:noop,info:noop,warn:noop,error:noop,debug:noop,group:noop,groupEnd:noop,time:noop,timeEnd:noop});
  const request = (url, options, callback) => {
    if (typeof options === 'function') { callback = options; options = {}; }
    if (typeof callback !== 'function') throw new Error('lx.request requires a callback');
    if (++requestCount > 24) throw new Error('Source network request limit exceeded');
    let cancelled = false;
    requests.push(() => {
      if (cancelled) return;
      const response = JSON.parse(__hostRequest(JSON.stringify({url:String(url),options:options||{}})));
      if (!response.ok) callback(new Error(response.error || 'Network request denied'));
      else {
        const result = {statusCode:response.status || response.statusCode || 200,headers:response.headers||{},body:response.body};
        callback(null,result,result.body);
      }
    });
    return () => { cancelled = true; };
  };
  const http = (url, options) => new Promise((resolve,reject) => request(url, options||{}, (err,res) => err ? reject(err) : resolve(res)));
  const unsupported = name => () => { throw new Error('Unsupported LX API: '+name); };
  // Upstream LX delegates to Node Hash.update(data) without an encoding
  // argument: strings are UTF-8; TypedArray/DataView inputs hash raw bytes.
  // lyswhut/lx-music-desktop@84b463818107c13933505d937519f3554225f537
  // src/main/modules/userApi/renderer/preload.js:286-287
  const hostMd5 = globalThis.__hostMd5;
  const hostAes128Ecb = globalThis.__hostAes128Ecb;
  const hostBufferToString = globalThis.__hostBufferToString;
  delete globalThis.__hostMd5;
  delete globalThis.__hostAes128Ecb;
  delete globalThis.__hostBufferToString;
  const cryptoBytes = (input,label) => {
    const limit=1024*1024; let bytes;
    if(typeof input==='string') {
      if(input.length>limit) throw new RangeError(label+' input exceeds 1 MiB');
      bytes=[];
      for(let i=0;i<input.length;i++) {
        let cp=input.charCodeAt(i);
        if(cp>=0xd800&&cp<=0xdbff) {
          const next=input.charCodeAt(i+1);
          if(next>=0xdc00&&next<=0xdfff){cp=0x10000+((cp-0xd800)<<10)+(next-0xdc00);i++}else cp=0xfffd;
        } else if(cp>=0xdc00&&cp<=0xdfff) cp=0xfffd;
        if(cp<0x80)bytes.push(cp);
        else if(cp<0x800)bytes.push(0xc0|(cp>>6),0x80|(cp&63));
        else if(cp<0x10000)bytes.push(0xe0|(cp>>12),0x80|((cp>>6)&63),0x80|(cp&63));
        else bytes.push(0xf0|(cp>>18),0x80|((cp>>12)&63),0x80|((cp>>6)&63),0x80|(cp&63));
        if(bytes.length>limit)throw new RangeError(label+' input exceeds 1 MiB');
      }
    } else if(ArrayBuffer.isView(input)) {
      if(input.byteLength>limit)throw new RangeError(label+' input exceeds 1 MiB');
      bytes=Array.from(new Uint8Array(input.buffer,input.byteOffset,input.byteLength));
    } else throw new TypeError(label+' input must be a string, TypedArray or DataView');
    return bytes;
  };
  const md5 = input => hostMd5(cryptoBytes(input,'MD5'));
  // Official LX preload.js:275-277 uses createCipheriv + default padding.
  // Only the dynamically observed aes-128-ecb mode is currently implemented.
  const aesEncrypt = (input,mode,key,iv) => {
    if(typeof mode!=='string'||mode.toLowerCase()!=='aes-128-ecb')throw new Error('Unsupported LX AES mode: '+String(mode));
    const dataBytes=cryptoBytes(input,'AES'),keyBytes=cryptoBytes(key,'AES key');
    if(keyBytes.length!==16)throw new RangeError('AES-128 requires a 16-byte key');
    if(iv!==null&&cryptoBytes(iv,'AES IV').length!==0)throw new RangeError('AES-ECB requires an empty IV');
    return new Uint8Array(hostAes128Ecb(dataBytes,keyBytes));
  };
  const crypto = new Proxy({md5,aesEncrypt}, {get:(target,key) => Object.prototype.hasOwnProperty.call(target,key) ? target[key] : unsupported('utils.crypto.'+String(key))});
  // Official LX preload.js:294-295: Buffer.from(buf,'binary').toString(format).
  // Unlike crypto.update, Buffer.from(TypedArray) converts each element to u8.
  const bufferBytes = input => {
    const limit=1024*1024;let length,read;
    if(typeof input==='string'){length=input.length;read=i=>input.charCodeAt(i)&255;}
    else if(input instanceof ArrayBuffer){
      if(input.byteLength>limit)throw new RangeError('Buffer input exceeds 1 MiB');
      return Array.from(new Uint8Array(input));
    }else{
      if(input&&input.type==='Buffer'&&Array.isArray(input.data))input=input.data;
      if(!input||(!Array.isArray(input)&&!ArrayBuffer.isView(input)&&!(typeof input==='object'&&'length' in input)))throw new TypeError('Buffer input must be a string, ArrayBuffer, Array or array-like object');
      length=typeof input.length==='number'&&!Number.isNaN(input.length)?Math.max(0,Math.floor(input.length)):0;
      read=i=>input[i]&255;
    }
    if(length>limit)throw new RangeError('Buffer input exceeds 1 MiB');
    const result=[];for(let i=0;i<length;i++)result.push(read(i));return result;
  };
  const bufToString = (input,format) => {
    const bytes=bufferBytes(input);
    // Node Buffer.toString returns early for an empty buffer, even when
    // passed an otherwise invalid encoding. Non-empty input still rejects it.
    if(bytes.length===0)return '';
    if(format===undefined)format='utf8';
    if(typeof format!=='string')throw new TypeError('Unknown encoding: '+String(format));
    const encoding=format.toLowerCase();
    if(['latin1','binary','ascii','utf16le','utf-16le','ucs2','ucs-2'].includes(encoding)){
      let out='',chunk=[];const wide=['utf16le','utf-16le','ucs2','ucs-2'].includes(encoding);
      for(let i=0;i+(wide?1:0)<bytes.length;i+=wide?2:1){
        chunk.push(wide?bytes[i]|(bytes[i+1]<<8):bytes[i]&(encoding==='ascii'?127:255));
        if(chunk.length===4096){out+=String.fromCharCode(...chunk);chunk=[];}
      }return out+String.fromCharCode(...chunk);
    }
    if(!['utf8','utf-8','hex','base64','base64url'].includes(encoding))throw new TypeError('Unknown encoding: '+format);
    return hostBufferToString(bytes,encoding);
  };
  const buffer = new Proxy({bufToString}, {get:(target,key) => Object.prototype.hasOwnProperty.call(target,key) ? target[key] : unsupported('utils.buffer.'+String(key))});
  globalThis.lx = Object.freeze({
    // LX exposes its source API version here, not the desktop app release.
    EVENT_NAMES:names,env:'desktop',version:'2.0.0',
    get currentScriptInfo() { return {...header,rawScript:sourceText||''}; },
    request,
    on:(event,fn) => {
      if (event!==names.request) return Promise.reject(new Error('Unsupported LX event listener: '+String(event)));
      if (typeof fn!=='function') return Promise.reject(new Error('Event handler must be a function'));
      handlers.set(event,fn);
      return Promise.resolve();
    },
    send:(event,data) => {
      if (event!==names.inited) return Promise.reject(new Error('Unsupported LX send event: '+String(event)));
      if (initialized) return Promise.reject(new Error('Source initialized twice'));
      initialized=data;
      return Promise.resolve();
    },
    utils:Object.freeze({crypto,buffer}),
  });
  globalThis.auralis = Object.freeze({
    version:'1',http,
    register:source => { if(nativeSource) throw new Error('Source registered twice'); if(!source || typeof source!=='object') throw new Error('Expected plugin object'); nativeSource=source; },
  });
  const actionMap = {search:'search',musicSearch:'search',musicUrl:'get_song_url',lyric:'get_lyrics',pic:'get_cover',get_song_detail:'get_song_detail',get_album:'get_album',get_artist:'get_artist'};
  const nativeActions = ['search','get_song_detail','get_song_url','get_lyrics','get_album','get_artist','get_cover'];
  const metadata = () => {
    const platforms = {}; const capabilities = new Set();
    if(kind==='lx') {
      if(!initialized || !initialized.sources || typeof initialized.sources!=='object') throw new Error('LX source did not send a valid inited manifest');
      if(typeof handlers.get(names.request)!=='function') throw new Error('LX source did not register a request handler');
      for(const [key,item] of Object.entries(initialized.sources)) {
        if(!item || !Array.isArray(item.actions)) continue;
        const actions = item.actions.filter(x => typeof x==='string').slice(0,32);
        for(const action of actions) if(actionMap[action]) capabilities.add(actionMap[action]);
        platforms[key] = {name:String(item.name||key),actions,qualitys:Array.isArray(item.qualitys)?item.qualitys:[]};
      }
      if(!Object.keys(platforms).length) throw new Error('LX source has no supported platforms');
      return {...header,kind,platforms,capabilities:[...capabilities],domains:[]};
    }
    if(!nativeSource) throw new Error('Native source must call auralis.register');
    for(const action of nativeActions) if(typeof nativeSource[action]==='function') capabilities.add(action);
    if(!capabilities.size) throw new Error('Native source exports no supported capabilities');
    if(nativeSource.platforms===undefined) {
      platforms.native={name:String(nativeSource.name||header.name),actions:[...capabilities],qualitys:[]};
    } else {
      const declared=nativeSource.platforms;
      if(!declared || typeof declared!=='object' || Array.isArray(declared)) throw new Error('Native platforms must be an object');
      const entries=Object.entries(declared);
      if(!entries.length || entries.length>24) throw new Error('Native platform declaration exceeds limits');
      for(const [key,item] of entries) {
        if(!/^[A-Za-z0-9_-]{1,32}$/.test(key) || !item || typeof item!=='object' || Array.isArray(item)) throw new Error('Invalid native platform declaration');
        if(!Array.isArray(item.actions) || item.actions.length>32 || item.actions.some(action=>typeof action!=='string'||action.length>64||!capabilities.has(action))) throw new Error('Native platform actions must name exported capabilities');
        const qualitys=item.qualitys===undefined?[]:item.qualitys;
        if(!Array.isArray(qualitys) || qualitys.length>32 || qualitys.some(quality=>typeof quality!=='string'||quality.length>64)) throw new Error('Invalid native platform quality declaration');
        Object.defineProperty(platforms,key,{value:{name:String(item.name||key),actions:[...new Set(item.actions)],qualitys:[...qualitys]},enumerable:true});
      }
    }
    return {...header,id:nativeSource.id||'',name:String(nativeSource.name||header.name),version:String(nativeSource.version||header.version),description:String(nativeSource.description||header.description||''),kind,platforms,capabilities:[...capabilities],domains:Array.isArray(nativeSource.domains)?nativeSource.domains:[]};
  };
  let pendingOperation, pendingParams;
  const launch = () => {
    if(status!=='pending' || pendingOperation===undefined) return;
    if(kind==='lx' && !initialized) return;
    const operation = pendingOperation, params = pendingParams; pendingOperation=undefined;
    const manifest = metadata();
    if(operation==='inspect') { finish(manifest); return; }
    if(!manifest.capabilities.includes(operation)) throw new Error('Capability not supported: '+operation);
    if(kind==='auralis') { Promise.resolve(nativeSource[operation](params)).then(finish,fail); return; }
    const platform = String(params.platform || params.source || Object.keys(manifest.platforms)[0]);
    const platformInfo=manifest.platforms[platform];
    if(!platformInfo) throw new Error('LX platform not supported: '+platform);
    const action=platformInfo.actions.find(name=>actionMap[name]===operation);
    if(!action) throw new Error('Capability '+operation+' is unavailable for LX platform '+platform);
    const musicInfo=params.musicInfo || params.song || params;
    const info=operation==='search' ? {...params,keyword:params.keyword||params.query||'',limit:params.limit||20,page:params.page||1} : {...params,musicInfo,type:params.quality||params.type||'128k'};
    Promise.resolve(handlers.get(names.request)({source:platform,action,info})).then(finish,fail);
  };
  return Object.freeze({
    setup:(format,info,raw) => {kind=format;header=info;sourceText=raw;},
    start:(operation,params) => {pendingOperation=operation;pendingParams=params||{};try{launch();}catch(e){fail(e);}},
    tick:() => {
      if (requests.length) {
        try { requests.shift()(); } catch(e) { fail(e); }
      }
      for(const [id,timer] of timers) if(timer.at<=Date.now()) {
        timers.delete(id);
        try{timer.fn(...timer.args);}catch(e){fail(e);}
        if(timer.repeat) {timer.at=Date.now()+timer.repeat;timers.set(id,timer);}
      }
      try{launch();}catch(e){fail(e);}
    },
    state:() => ({status,value,error}),
  });
})();
