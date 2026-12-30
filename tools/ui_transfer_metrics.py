"""Observe native IPC metadata without changing requests, replies or file bytes."""

import json
from pathlib import Path

from native_fixture import write_json

SCRIPT = r"""
if (window.openmisNativeTransferMetrics) throw new Error('Already observing this document');
const metrics={commands:{},selections:[],jobs:{},downloads:[],problems:[],violations:[],binary_bytes:0};
window.openmisNativeTransferMetrics=metrics;
const original=window.fetch;
const fail=reason=>{if(metrics.violations.length<32)metrics.violations.push(reason)};
function inspect(value,depth=0){
  if(depth>16){fail('deep IPC value');return}
  if(value instanceof ArrayBuffer || ArrayBuffer.isView(value)){
    metrics.binary_bytes+=value.byteLength;fail('binary IPC value');return;
  }
  if(value instanceof Blob){metrics.binary_bytes+=value.size;fail('Blob IPC value');return}
  if(typeof value==='string' && value.length>1048576)fail('oversized IPC string');
  if(value && typeof value==='object'){
    const values=Object.values(value);if(values.length>10000){fail('oversized IPC collection');return}
    for(const child of values)inspect(child,depth+1);
  }
}
function keys(value,expected){
  if(!value || Object.keys(value).sort().join(',')!==expected.split(',').sort().join(','))fail('unexpected IPC fields');
}
const handles=new Set();
const known={desktop_choose_files:'directory',desktop_choose_destination:'name',
 desktop_begin_upload:'handles,transfer',desktop_upload_progress:'job',desktop_pause_upload:'job',
 desktop_forget_upload:'job',desktop_download_step:'handle,source,total,offset',
 desktop_pause_download:'handle',desktop_finish_download:'handle',desktop_discard_selection:'handle'};
function sent(command,args){
  metrics.commands[command]=(metrics.commands[command]||0)+1;
  inspect(args);
  if(command==='desktop_request'){
    keys(args,'request');const req=args.request;
    if(/\/chunks\/|\/content(?:\?|$)/.test(req.url))fail('file payload route through JSON bridge');
    if(req.body){try{JSON.parse(req.body)}catch{fail('non-JSON request body')}}
  }else if(known[command]!==undefined){
    keys(args,known[command]);
    for(const handle of args.handles || (args.handle ? [args.handle] : [])){
      if(!handles.has(handle))fail('unapproved selection handle');
    }
  }else fail('unobserved command '+command);
}
function received(command,args,value,ok){
    inspect(value);
    if(!ok){
      if(command==='desktop_choose_files' && value==='cancelled')metrics.cancelled_chooser=true;
      return;
    }
    if(command==='desktop_choose_files' || command==='desktop_choose_destination'){
      for(const file of command==='desktop_choose_files'?value:[value]){
        keys(file,'handle,name,size_bytes');
        if(!/^[a-f0-9-]{36}$/.test(file.handle)||file.name.startsWith('/')||file.name.split('/').includes('..'))fail('non-opaque selection');
        handles.add(file.handle);metrics.selections.push(file);
      }
    }else if(command==='desktop_upload_progress'){
      keys(value,'state,phase,path,done,total,result,error,unauthenticated,peak_payload_buffer_bytes');
      const previous=metrics.jobs[args.job]||{peak:0,states:[],last_done:'0'};
      if(!/^\d+$/.test(value.peak_payload_buffer_bytes))fail('missing measured upload capacity');
      previous.peak=Math.max(previous.peak,Number(value.peak_payload_buffer_bytes));
      previous.last_done=value.done;
      if(!previous.states.includes(value.state))previous.states.push(value.state);
      previous.checksum_rejected=previous.checksum_rejected||!!value.error?.includes('differs from an already accepted chunk');
      metrics.jobs[args.job]=previous;
    }else if(command==='desktop_download_step'){
      keys(value,'offset,digest,finished,payload_buffer_bytes');
      if(!/^\d+$/.test(value.payload_buffer_bytes))fail('missing measured download capacity');
      metrics.downloads.push({offset:value.offset,capacity:Number(value.payload_buffer_bytes),finished:value.finished});
    }else if(command==='desktop_request' && value.status>=400){
      const body=JSON.parse(value.body);
      metrics.problems.push({path:new URL(args.request.url).pathname,status:value.status,code:body.code});
    }
}
window.fetch=async function(input,options,...rest){
  const uri=new URL(typeof input==='string'?input:input.url);
  if(uri.protocol!=='ipc:' && uri.hostname!=='ipc.localhost')return original.call(this,input,options,...rest);
  const command=decodeURIComponent(uri.pathname.slice(1));let args;
  try{args=JSON.parse(options.body);sent(command,args)}catch{fail('unreadable IPC request')}
  const response=await original.call(this,input,options,...rest);
  try{
    const copy=response.clone();
    if(!(copy.headers.get('content-type')||'').startsWith('application/json')){
      fail('non-JSON IPC response');
    }else{
      const reader=copy.body.getReader(), chunks=[];let size=0;
      while(true){
        const part=await reader.read();if(part.done)break;
        size+=part.value.byteLength;
        if(size>1048576){await reader.cancel();fail('oversized IPC response');break}
        chunks.push(part.value);
      }
      if(size<=1048576){
        const bytes=new Uint8Array(size);let offset=0;
        for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.length}
        received(command,args,JSON.parse(new TextDecoder().decode(bytes)),copy.headers.get('Tauri-Response')==='ok');
      }
    }
  }catch{fail('unreadable IPC response')}
  return response;
};
return window.fetch!==original;
"""


def install(page):
    assert page.evaluate(SCRIPT)


def snapshot(page):
    value = page.evaluate("return window.openmisNativeTransferMetrics")
    assert value and not value["violations"], value and value["violations"]
    assert value["binary_bytes"] == 0
    return value


def save(root, phases):
    # Full fixture paths never enter the webview or this metadata inventory.
    raw = json.dumps(phases)
    assert str(Path(root).resolve()) not in raw
    write_json(root / "native-transfer-ipc.json", phases)
    capacities = [j["peak"] for p in phases for j in p["jobs"].values()]
    capacities += [d["capacity"] for p in phases for d in p["downloads"]]
    assert capacities and 0 < max(capacities) <= 8_388_608
    return max(capacities)
