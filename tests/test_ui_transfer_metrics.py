"""Controlled observer regression; this does not qualify a native file workflow."""

import sys
from pathlib import Path

import pytest
from playwright.sync_api import sync_playwright

sys.path.insert(0, str(Path(__file__).parents[1] / "tools"))
from ui_transfer_metrics import SCRIPT  # noqa: E402
from ui_transfers import validate_settings  # noqa: E402


def test_large_case_rejects_small_or_inexact_fixture_limits_before_starting():
    size = 10 * 1024**3
    for limit in [None, True, 32 * 1024**2, float(size)]:
        with pytest.raises(ValueError, match="file limit"):
            validate_settings({"max_file_bytes": limit})
    with pytest.raises(ValueError, match="preservation"):
        validate_settings({"max_file_bytes": size, "preservation_max_total_file_bytes": size - 1})
    validate_settings({"max_file_bytes": size})


@pytest.mark.integration
def test_ipc_observer_preserves_original_replies_and_rejects_unexpected_payload_shapes():
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(headless=True)
        try:
            page = browser.new_page()
            page.evaluate("""() => {
              window.replies=[];window.requests=[];
              window.fetch=async (input,options)=>{
                requests.push({input,body:options.body});
                const next=replies.shift();
                window.originalReply=new Response(JSON.stringify(next.value),{
                  headers:{'content-type':'application/json','Tauri-Response':next.ok?'ok':'error'}});
                return originalReply;
              };
            }""")
            assert page.evaluate("() => {" + SCRIPT + "}")
            result = page.evaluate("""async () => {
              const selected={handle:'c24c4f6b-b26b-4bfc-a37d-e9ac65fdbd8b',name:'measured ü.bin',size_bytes:'9'};
              async function invoke(command,args,value,ok=true){
                replies.push({value,ok});const body=JSON.stringify(args);
                const response=await fetch('ipc://localhost/'+command,{method:'POST',body});
                if(response!==originalReply || requests.at(-1).body!==body)throw Error('Observer changed IPC');
                return await response.json();
              }
              const received=await invoke('desktop_choose_files',{directory:false},[selected]);
              const cancelled=await invoke('desktop_choose_files',{directory:false},'cancelled',false);
              await invoke('desktop_begin_upload',{handles:[selected.handle],transfer:'fixture'},'job');
              await invoke('desktop_upload_progress',{job:'job'},
                {state:'completed',phase:'Hashing and staging selected files',path:selected.name,
                 done:'9',total:'9',result:{file_checksums:[]},error:null,unauthenticated:false,
                 peak_payload_buffer_bytes:'9'});
              await invoke('desktop_pause_download',{handle:selected.handle},null);
              const clean=structuredClone(openmisNativeTransferMetrics);
              const bad={offset:'9',digest:'a'.repeat(64),finished:true,payload_buffer_bytes:'9',unexpected:'sensitive-fixture-value'};
              const unchanged=await invoke('desktop_download_step',
                {handle:selected.handle,source:{kind:'entity_file'},total:'9',offset:'0'},bad);
              return {received,cancelled,clean,unchanged,metrics:openmisNativeTransferMetrics};
            }""")
            assert result["received"][0]["name"] == "measured ü.bin"
            assert result["cancelled"] == "cancelled"
            assert result["clean"]["cancelled_chooser"] is True
            assert result["clean"]["violations"] == []
            assert result["clean"]["jobs"]["job"]["peak"] == 9
            assert result["clean"]["commands"]["desktop_pause_download"] == 1
            assert result["unchanged"]["unexpected"] == "sensitive-fixture-value"
            assert result["metrics"]["violations"] == ["unexpected IPC fields"]
            assert "sensitive-fixture-value" not in str(result["metrics"])
        finally:
            browser.close()
