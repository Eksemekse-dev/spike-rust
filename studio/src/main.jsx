import React, { useEffect, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import Editor from "@monaco-editor/react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity, Bluetooth, Cable, ChevronDown, CircleHelp, Code2, Cpu,
  Download, FileCode2, Folder, HardDriveUpload, Play, Plus, Radio,
  Settings2, Terminal, Upload, Usb, Zap
} from "lucide-react";
import "./style.css";

const starter = `// SpikeRust — natywny kod maszynowy SPRB (STM32F413 Cortex-M4F, bez MicroPythona)
fn main() {
    hub::log("SpikeRust Native Boot!");
    light::write("RUST");
    for i in 0..3 {
        let dist = sensor::distance_mm(Port::B);
        hub::log_var("Dystans mm", dist);
        if dist < 150 {
            motor::run(Port::A, 60);
            light::pixel(2, 2, 10);
        }
        sleep_ms(400);
    }
    motor::stop(Port::A);
    light::clear();
}`;

const EXAMPLE_MOTOR_PATROL = `// Przykład: Patrol z czujnikiem siły i diodami 5x5
fn main() {
    hub::log("Start patrolu SpikeRust");
    motor::run(Port::A, 50);
    motor::run(Port::B, -50);
    for step in 0..4 {
        let f = sensor::force_n(Port::C);
        hub::log_var("Krok", step);
        if f > 200 {
            hub::log("Wykryto przeszkode!");
            motor::stop(Port::A);
            motor::stop(Port::B);
            light::pixel(2, 2, 10);
            break;
        }
        sleep_ms(250);
    }
    motor::stop(Port::A);
    motor::stop(Port::B);
}`;

function App() {
  const [code, setCode] = useState(starter);
  const [compiled, setCompiled] = useState(null);
  const [compiling, setCompiling] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [flashing, setFlashing] = useState(false);
  const [flashProgress, setFlashProgress] = useState(null);
  const [activeFile, setActiveFile] = useState("main.rs");
  const [tab, setTab] = useState("terminal");
  const [hubs, setHubs] = useState([]);
  const [usbHubs, setUsbHubs] = useState([]);
  const [selectedUsbId, setSelectedUsbId] = useState(null);
  const [fwInfo, setFwInfo] = useState(null);
  const [scanning, setScanning] = useState(false);
  const [scanningUsb, setScanningUsb] = useState(false);
  const [connectedHub, setConnectedHub] = useState(null);
  const [logs, setLogs] = useState([
    { kind: "muted", text: "SpikeRust Studio 0.2.0 — natywny kompilator SPRB i flasher USB DFU (bez MicroPythona)" },
    { kind: "info", text: "Edytor gotowy. Wbudowany firmware ARM Cortex-M4F czeka na wgranie." }
  ]);

  const lineCount = useMemo(() => code.split("\n").length, [code]);
  const selectedUsb = useMemo(
    () => usbHubs.find((u) => u.id === selectedUsbId) || usbHubs.find((u) => u.dfu_ready) || usbHubs[0] || null,
    [usbHubs, selectedUsbId]
  );

  const addLog = (text, kind = "info") =>
    setLogs((old) => [...old, { text, kind }]);

  useEffect(() => {
    invoke("get_embedded_firmware_info")
      .then((info) => {
        setFwInfo(info);
        addLog(
          `Wbudowany firmware: ${info.name} (${info.arch}, ${info.bin_bytes} B @ ${info.flash_address}, CRC ${info.crc32}).`,
          "success"
        );
      })
      .catch((e) => addLog(`Błąd odczytu wbudowanego firmware: ${String(e)}`, "warn"));

    const stops = [];
    listen("hub-console-log", (event) => {
      setLogs((old) => [...old, { text: String(event.payload), kind: "info" }]);
    }).then((stop) => stops.push(stop));

    listen("hub-upload-progress", (event) => {
      const progress = event.payload;
      setLogs((old) => [
        ...old,
        {
          text: `Upload BLE: ${progress.sent_chunks}/${progress.total_chunks} chunków · ${progress.sent_bytes}/${progress.total_bytes} B`,
          kind: "info"
        }
      ]);
    }).then((stop) => stops.push(stop));

    listen("hub-upload-finished", (event) => {
      const result = event.payload;
      setLogs((old) => [
        ...old,
        {
          text: `Wysłano natywną binarkę ${result.filename} do slotu ${result.slot} (${result.bytes_uploaded} B)${result.started ? " i uruchomiono" : ""}.`,
          kind: "success"
        }
      ]);
    }).then((stop) => stops.push(stop));

    listen("hub-flash-progress", (event) => {
      const ev = event.payload;
      setFlashProgress(ev);
      if (ev.stage === "erase" || ev.stage === "manifest" || ev.current === ev.total) {
        setLogs((old) => [...old, { text: `[DFU] ${ev.message}`, kind: "info" }]);
      }
    }).then((stop) => stops.push(stop));

    listen("hub-program-flow", (event) => {
      const action = Number(event.payload) === 0 ? "start" : "stop";
      setLogs((old) => [...old, { text: `Hub zgłosił: program ${action}.`, kind: "info" }]);
    }).then((stop) => stops.push(stop));

    return () => { stops.forEach((stop) => stop()); };
  }, []);

  const scanUsbDevices = async () => {
    setScanningUsb(true);
    addLog("Skanowanie portów USB pod kątem LEGO SPIKE Prime (DFU 0694:0008 / Normal 0694:0009)…");
    try {
      const list = await invoke("scan_usb_devices");
      setUsbHubs(list);
      if (list.length === 0) {
        addLog("Nie wykryto huba LEGO na USB. Przytrzymaj przycisk Bluetooth podczas podłączania USB, aby wejść w tryb DFU.", "warn");
      } else {
        const ready = list.find((d) => d.dfu_ready) || list[0];
        setSelectedUsbId(ready.id);
        list.forEach((d) => {
          addLog(`USB ${d.vendor_id.toString(16).padStart(4, "0")}:${d.product_id.toString(16).padStart(4, "0")} — ${d.name} [${d.mode}]. ${d.hint}`, d.dfu_ready ? "success" : "warn");
        });
      }
    } catch (error) {
      addLog(String(error), "warn");
    } finally {
      setScanningUsb(false);
    }
  };

  const flashFirmware = async () => {
    setFlashing(true);
    setFlashProgress({ stage: "init", current: 0, total: 100, message: "Otwieranie urządzenia USB DFU…" });
    addLog("Rozpoczynanie wgrywania wbudowanego natywnego firmware SpikeRust (STM32F413 @ 0x08008000)…");
    try {
      const bytes = await invoke("flash_embedded_firmware", {
        deviceId: selectedUsb?.dfu_ready ? selectedUsb.id : null
      });
      addLog(`Sukces! Wgrano ${bytes} B natywnego firmware SpikeRust na hub SPIKE Prime.`, "success");
    } catch (error) {
      addLog(`Błąd wgrywania firmware DFU: ${String(error)}`, "warn");
    } finally {
      setFlashing(false);
    }
  };

  const flashProgramUsb = async () => {
    setFlashing(true);
    try {
      const res = compiled || await compileProgram();
      addLog(`Wgrywanie natywnego programu main.sprb (${res.size_bytes} B) do sektora 0x080E0000 przez USB DFU…`);
      const bytes = await invoke("flash_user_program_usb", {
        deviceId: selectedUsb?.dfu_ready ? selectedUsb.id : null,
        program: res.binary
      });
      addLog(`Wgrano natywny program użytkownika (${bytes} B) do pamięci Flash huba!`, "success");
    } catch (error) {
      addLog(`Wgrywanie programu USB nie powiodło się: ${String(error)}`, "warn");
    } finally {
      setFlashing(false);
    }
  };

  const exportFirmware = async () => {
    try {
      const path = await invoke("export_embedded_dfu", { filename: "spikerust-hub.dfu" });
      addLog(`Zapisano obraz firmware DfuSe na dysku: ${path}`, "success");
    } catch (error) {
      addLog(`Nie udało się wyeksportować DFU: ${String(error)}`, "warn");
    }
  };

  const scanHubs = async () => {
    setScanning(true);
    addLog("Skanowanie BLE w poszukiwaniu SPIKE Prime…");
    try {
      const devices = await invoke("scan_hubs");
      setHubs(devices);
      if (devices.length === 0) {
        addLog("Nie znaleziono huba BLE. Sprawdź Bluetooth lub użyj USB DFU.", "warn");
      } else {
        addLog(`Wykryto ${devices.length} hub(y) BLE SPIKE Prime.`, "success");
      }
    } catch (error) {
      addLog(String(error), "warn");
    } finally {
      setScanning(false);
    }
  };

  const connectHub = async (hub) => {
    addLog(`Łączenie BLE z ${hub.name}…`);
    try {
      const info = await invoke("connect_hub", { id: hub.id });
      setConnectedHub(hub);
      addLog(`Połączono z ${hub.name}. Firmware ${info.firmware_major}.${info.firmware_minor}.${info.firmware_build}; max chunk ${info.max_chunk_size} B.`, "success");
    } catch (error) {
      addLog(String(error), "warn");
    }
  };

  const disconnectHub = async () => {
    try {
      await invoke("disconnect_hub");
      setConnectedHub(null);
      addLog("Rozłączono hub BLE.", "success");
    } catch (error) {
      addLog(String(error), "warn");
    }
  };

  const compileProgram = async () => {
    setCompiling(true);
    try {
      const res = await invoke("compile_source", { source: code });
      setCompiled(res);
      addLog(
        `Skompilowano natywnie do SPRB: ${res.size_bytes} B (${res.instruction_count} instrukcji, stałe ${res.const_pool_bytes} B, CRC 0x${res.crc32.toString(16).toUpperCase().padStart(8, "0")}). Zero MicroPythona!`,
        "success"
      );
      return res;
    } catch (error) {
      addLog(`Błąd kompilacji: ${String(error)}`, "warn");
      throw error;
    } finally {
      setCompiling(false);
    }
  };

  const uploadProgram = async () => {
    if (!connectedHub) {
      addLog("Brak połączenia BLE — podłącz hub przez Bluetooth LE lub użyj 'Wgraj przez USB DFU'.", "warn");
      return;
    }
    setUploading(true);
    try {
      const res = compiled || await compileProgram();
      await invoke("upload_program", {
        filename: "main.sprb",
        slot: 0,
        program: res.binary,
        startAfterUpload: true
      });
    } catch (error) {
      addLog(`Upload BLE nie powiódł się: ${String(error)}`, "warn");
    } finally {
      setUploading(false);
    }
  };

  const saveFile = async () => {
    try {
      const bytes = Array.from(new TextEncoder().encode(code));
      const path = await invoke("export_binary_file", { filename: activeFile, data: bytes });
      addLog(`Zapisano ${activeFile} -> ${path}`, "success");
    } catch (error) {
      addLog(String(error), "warn");
    }
  };

  const usbReady = Boolean(selectedUsb?.dfu_ready);
  const flashPercent = flashProgress?.total ? Math.round((flashProgress.current * 100) / flashProgress.total) : 0;

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand"><div className="brand-mark"><Zap size={19} fill="currentColor" /></div><span>spike<span className="brand-accent">rust</span></span><span className="studio-tag">NATIVE STUDIO</span></div>
        <div className="project-label"><Folder size={15}/> Mój projekt natywny <ChevronDown size={14}/></div>
        <div className="top-actions">
          <div className="connection-pill"><span className={`dot ${usbReady ? "green" : connectedHub ? "green" : "gray"}`}/> {usbReady ? `USB DFU: ${selectedUsb.name}` : connectedHub ? `BLE: ${connectedHub.name}` : "Hub niepodłączony"}</div>
          <button className="icon-button" title="Eksportuj wbudowany firmware .dfu" onClick={exportFirmware}><Download size={17}/></button>
        </div>
      </header>
      <div className="workspace">
        <aside className="sidebar">
          <div className="side-heading">EKSPLORATOR <Plus size={15}/></div>
          <div className="tree-root"><Folder size={15} className="folder-icon"/> spike-native-project</div>
          <button className="tree-file selected" onClick={() => setActiveFile("main.rs")}><FileCode2 size={15}/> main.rs <span className="file-dot"/></button>
          <button className="tree-file" onClick={() => setTab("disasm")}><FileCode2 size={15}/> main.sprb {compiled ? `(${compiled.size_bytes}B)` : ""}</button>
          <div className="side-divider"/>
          <div className="side-heading">FIRMWARE &amp; HUB</div>
          <div className="device-card">
            <div className="device-icon"><Cpu size={21}/></div>
            <div>
              <strong>{fwInfo ? fwInfo.name : "spikerust-hub"}</strong>
              <small>{fwInfo ? `${fwInfo.bin_bytes} B · ${fwInfo.flash_address}` : "STM32F413 Cortex-M4F"}</small>
            </div>
            <span className={`dot ${usbReady ? "green" : "gray"}`}/>
          </div>
          <div className="transport-row"><Usb size={15}/><span>USB DFU</span><span className="status-text">{usbReady ? "Tryb DFU gotowy" : usbHubs.length ? usbHubs[0].mode : "Niepodłączono"}</span></div>
          <div className="transport-row"><Bluetooth size={15}/><span>Bluetooth LE</span><span className="status-text">{connectedHub ? "Połączono" : "Niepodłączono"}</span></div>
          <button className="outline-button connect-button" onClick={scanUsbDevices} disabled={scanningUsb}><Usb size={15}/> {scanningUsb ? "Skanuję USB…" : "Wykryj USB / DFU"}</button>
          <button className="flash-button" onClick={flashFirmware} disabled={flashing}><HardDriveUpload size={15}/> {flashing ? `Wgrywam ${flashPercent}%…` : "Wgraj wbudowany firmware"}</button>
          {flashProgress && flashing && (
            <div className="flash-progress-wrap">
              <div className="flash-progress-bar" style={{ width: `${flashPercent}%` }} />
            </div>
          )}
          <button className="outline-button connect-button" onClick={scanHubs} disabled={scanning}><Cable size={15}/> {scanning ? "Skanuję BLE…" : "Wykryj huby BLE"}</button>
          {usbHubs.map((u) => <button className="resource-link" key={u.id} onClick={() => setSelectedUsbId(u.id)}><Usb size={14}/>{u.name} · {u.mode}</button>)}
          {hubs.map((hub) => <button className="resource-link" key={hub.id} onClick={() => connectHub(hub)}><Bluetooth size={14}/>{hub.name} · {hub.rssi ?? "?"} dBm · Połącz</button>)}
          {connectedHub && <button className="resource-link" onClick={disconnectHub}>Rozłącz {connectedHub.name}</button>}
          <div className="side-divider"/>
          <div className="side-heading">NARZĘDZIA</div>
          <button className="resource-link" onClick={() => setCode(EXAMPLE_MOTOR_PATROL)}><Code2 size={15}/> Załaduj przykład: Patrol</button>
          <button className="resource-link" onClick={exportFirmware}><Download size={15}/> Zapisz spikerust-hub.dfu</button>
          <button className="resource-link" onClick={() => addLog("API natywne: hub::log, hub::log_var, motor::run/stop, sensor::*, light::write/pixel/clear, sleep_ms, let, for, loop, if, break.", "info")}><CircleHelp size={15}/> Składnia SpikeRust</button>
          <div className="sidebar-bottom"><span className="tiny-orb"/> Native ARMv7E-M <span>v0.2.0</span></div>
        </aside>
        <main className="main-area">
          <div className="editor-toolbar">
            <div className="file-tab"><FileCode2 size={15}/> {activeFile}<span className="unsaved">●</span></div>
            <div className="editor-actions">
              <span className="language-label">SpikeRust Native (SPRB)</span>
              <button className="toolbar-button" onClick={saveFile}>Zapisz <span className="shortcut">Ctrl S</span></button>
              <button className="run-button" onClick={compileProgram} disabled={compiling}><Play size={14} fill="currentColor"/> {compiling ? "Kompiluję…" : "Kompiluj (SPRB)"}</button>
              <button className="deploy-button" onClick={flashProgramUsb} disabled={flashing}><HardDriveUpload size={14}/> Wgraj program USB</button>
              <button className="deploy-button" onClick={uploadProgram} disabled={uploading || !connectedHub}><Upload size={14}/> Wgraj BLE</button>
            </div>
          </div>
          <div className="editor-wrap">
            <Editor
              height="100%"
              language="rust"
              theme="vs-dark"
              value={code}
              onChange={(value) => { setCode(value ?? ""); setCompiled(null); }}
              options={{
                minimap: { enabled: false },
                fontSize: 14,
                fontFamily: "'JetBrains Mono', 'Cascadia Code', Consolas, monospace",
                lineNumbers: "on",
                roundedSelection: false,
                scrollBeyondLastLine: false,
                automaticLayout: true,
                tabSize: 4,
                padding: { top: 18, bottom: 18 },
                renderLineHighlight: "all",
                cursorBlinking: "smooth",
                smoothScrolling: true
              }}
            />
          </div>
          <div className="bottom-panel">
            <div className="panel-tabs">
              <button className={tab === "terminal" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("terminal")}><Terminal size={14}/> Terminal</button>
              <button className={tab === "disasm" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("disasm")}><Code2 size={14}/> Kod natywny SPRB</button>
              <button className={tab === "logs" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("logs")}><Activity size={14}/> Logi huba</button>
              <button className={tab === "problems" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("problems")}><Radio size={14}/> Problemy <span className="count">0</span></button>
              <button className="clear-button" onClick={() => setLogs([])}>Wyczyść</button>
            </div>
            <div className="console">
              {tab === "problems" ? <div className="empty-state">Brak zgłoszonych problemów.</div> :
               tab === "disasm" ? (
                 compiled ? <pre className="disasm-view">{compiled.disassembly}</pre> : <div className="empty-state">Kliknij „Kompiluj (SPRB)”, aby zobaczyć natywne instrukcje maszynowe zamiast MicroPythona.</div>
               ) :
               logs.map((log, i) => <div className={`log-line ${log.kind}`} key={i}><span className="log-prefix">{log.kind === "success" ? "✓" : log.kind === "warn" ? "!" : "›"}</span>{log.text}</div>)}
              {tab === "logs" && <div className="empty-state">Logi z USB DFU, konsoli i status programu pojawiają się tutaj.</div>}
            </div>
          </div>
          <footer className="statusbar"><div><span className="dot green"/> Natywny tryb STM32F413 (zero MicroPythona)</div><div>Ln {lineCount}, Col 1 <span className="status-sep"/> UTF-8 <span className="status-sep"/> SpikeRust Native</div></footer>
        </main>
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")).render(<App />);
