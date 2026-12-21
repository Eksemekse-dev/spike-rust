import React, { useEffect, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import Editor from "@monaco-editor/react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity, Bluetooth, Cable, ChevronDown, CircleHelp, Code2, Cpu,
  FileCode2, Folder, Play, Plus, Radio, Rocket, Settings2, Terminal,
  Upload, Usb, Zap
} from "lucide-react";
import "./style.css";

const starter = `// SpikeRust — składnia obsługiwana przez kompilator
fn main() {
    hub::log("SpikeRust start");
    motor::run(Port::A, 50);
    sleep_ms(1000);
    motor::stop(Port::A);
    light::write("SPIKE");
}`;

function App() {
  const [code, setCode] = useState(starter);\n  const [generatedProgram, setGeneratedProgram] = useState("");\n  const [compiling, setCompiling] = useState(false);\n  const [uploading, setUploading] = useState(false);
  const [activeFile, setActiveFile] = useState("main.rs");
  const [tab, setTab] = useState("terminal");
  const [hubs, setHubs] = useState([]);
  const [scanning, setScanning] = useState(false);
  const [connectedHub, setConnectedHub] = useState(null);
  const [logs, setLogs] = useState([
    { kind: "muted", text: "SpikeRust Studio 0.1.0 — interfejs developerski" },
    { kind: "info", text: "Edytor gotowy. Połączenie z hubem nie zostało jeszcze uruchomione." },
    { kind: "muted", text: "USB: niepodłączono  ·  BLE: niepodłączono" }
  ]);
  const lineCount = useMemo(() => code.split("\n").length, [code]);

  useEffect(() => {
    let unlisten;
    const stops = [];
    listen("hub-console-log", (event) => {
      setLogs((old) => [...old, { text: String(event.payload), kind: "info" }]);
    }).then((stop) => stops.push(stop));
    listen("hub-upload-progress", (event) => {
      const progress = event.payload;
      setLogs((old) => [...old, {
        text: `Upload: ${progress.sent_chunks}/${progress.total_chunks} chunków · ${progress.sent_bytes}/${progress.total_bytes} B`,
        kind: "info"
      }]);
    }).then((stop) => stops.push(stop));
    listen("hub-upload-finished", (event) => {
      const result = event.payload;
      setLogs((old) => [...old, {
        text: `Wysłano ${result.filename} do slotu ${result.slot} (${result.bytes_uploaded} B, ${result.chunks_uploaded} chunków)${result.started ? " i uruchomiono" : ""}.`,
        kind: "success"
      }]);
    }).then((stop) => stops.push(stop));
    listen("hub-program-flow", (event) => {
      const action = Number(event.payload) === 0 ? "start" : "stop";
      setLogs((old) => [...old, { text: `Hub zgłosił: program ${action}.`, kind: "info" }]);
    }).then((stop) => stops.push(stop));
    return () => { stops.forEach((stop) => stop()); };
  }, []);

  const addLog = (text, kind = "info") =>
    setLogs((old) => [...old, { text, kind }]);

  const scanHubs = async () => {
    setScanning(true);
    addLog("Skanowanie BLE w poszukiwaniu SPIKE Prime…");
    try {
      const devices = await invoke("scan_hubs");
      setHubs(devices);
      if (devices.length === 0) {
        addLog("Nie znaleziono huba. Sprawdź, czy hub jest włączony i widoczny przez Bluetooth.", "warn");
      } else {
        addLog(`Wykryto ${devices.length} hub(y) SPIKE Prime. Wybierz urządzenie z listy, aby połączyć się i wykonać handshake.`, "success");
      }
    } catch (error) {
      addLog(String(error), "warn");
    } finally {
      setScanning(false);
    }
  };

  const connectHub = async (hub) => {
    addLog(`Łączenie z ${hub.name} i negocjowanie protokołu…`);
    try {
      const info = await invoke("connect_hub", { id: hub.id });
      setConnectedHub(hub);
      addLog(`Połączono z ${hub.name}. Firmware ${info.firmware_major}.${info.firmware_minor}.${info.firmware_build}; max packet ${info.max_packet_size} B; max chunk ${info.max_chunk_size} B.`, "success");
    } catch (error) {
      addLog(String(error), "warn");
    }
  };

  const disconnectHub = async () => {
    try {
      await invoke("disconnect_hub");
      setConnectedHub(null);
      addLog("Rozłączono hub.", "success");
    } catch (error) {
      addLog(String(error), "warn");
    }
  };

  const compileProgram = async () => {
    setCompiling(true);
    try {
      const output = await invoke("compile_source", { source: code });
      setGeneratedProgram(output);
      addLog("Kompilacja zakończona. Wygenerowano program MicroPython dla dużego SPIKE Prime Huba.", "success");
      return output;
    } catch (error) {
      addLog(`Błąd kompilacji: ${String(error)}`, "warn");
      throw error;
    } finally {
      setCompiling(false);
    }
  };

  const uploadProgram = async () => {
    if (!connectedHub) {
      addLog("Najpierw połącz duży SPIKE Prime Hub przez BLE.", "warn");
      return;
    }
    setUploading(true);
    try {
      const output = generatedProgram || await compileProgram();
      const bytes = Array.from(new TextEncoder().encode(output));
      await invoke("upload_program", {
        filename: "main.py",
        slot: 0,
        program: bytes,
        startAfterUpload: true
      });
    } catch (error) {
      addLog(`Upload nie powiódł się: ${String(error)}`, "warn");
    } finally {
      setUploading(false);
    }
  };

  const saveFile = () => {
    const blob = new Blob([code], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = activeFile;
    a.click();
    URL.revokeObjectURL(url);
    addLog(`Zapisano lokalny plik ${activeFile}.`, "success");
  };

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand"><div className="brand-mark"><Zap size={19} fill="currentColor" /></div><span>spike<span className="brand-accent">rust</span></span><span className="studio-tag">STUDIO</span></div>
        <div className="project-label"><Folder size={15}/> Mój pierwszy projekt <ChevronDown size={14}/></div>
        <div className="top-actions">
          <div className="connection-pill"><span className={`dot ${connectedHub ? "green" : "gray"}`}/> {connectedHub ? connectedHub.name : "Hub niepodłączony"}</div>
          <button className="icon-button" title="Ustawienia"><Settings2 size={17}/></button>
        </div>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <div className="side-heading">EKSPOLORATOR <Plus size={15}/></div>
          <div className="tree-root"><Folder size={15} className="folder-icon"/> spike-project</div>
          <button className="tree-file selected"><FileCode2 size={15}/> main.rs <span className="file-dot"/></button>
          <button className="tree-file"><FileCode2 size={15}/> Cargo.toml</button>
          <div className="side-divider"/>
          <div className="side-heading">URZĄDZENIE</div>
          <div className="device-card">
            <div className="device-icon"><Cpu size={21}/></div>
            <div><strong>SPIKE Prime</strong><small>{connectedHub ? "Połączono przez BLE" : hubs.length ? "Wykryto hub — offline" : "Hub status: offline"}</small></div>
            <span className={`dot ${connectedHub ? "green" : "gray"}`}/>
          </div>
          <div className="transport-row"><Usb size={15}/><span>USB</span><span className="status-text">Niepodłączono</span></div>
          <div className="transport-row"><Bluetooth size={15}/><span>Bluetooth LE</span><span className="status-text">{connectedHub ? "Połączono" : "Niepodłączono"}</span></div>
          <button className="outline-button connect-button" onClick={scanHubs} disabled={scanning}><Cable size={15}/> {scanning ? "Skanowanie…" : "Wykryj huby BLE"}</button>
          {hubs.map((hub) => <button className="resource-link" key={hub.id} onClick={() => connectHub(hub)}><Bluetooth size={14}/>{hub.name} · {hub.rssi ?? "?"} dBm · Połącz</button>)}
          {connectedHub && <button className="resource-link" onClick={disconnectHub}>Rozłącz {connectedHub.name}</button>}
          <div className="side-divider"/>
          <div className="side-heading">SZYBKI START</div>
          <button className="resource-link" onClick={() => addLog("Dokumentacja API będzie dodana po ustaleniu interfejsu spike-rust.", "muted")}><CircleHelp size={15}/> Dokumentacja API</button>
          <button className="resource-link" onClick={() => addLog("Przykłady będą dostępne po ustaleniu docelowego runtime.", "muted")}><Code2 size={15}/> Przykłady Rust</button>
          <div className="sidebar-bottom"><span className="tiny-orb"/> SpikeRust Studio <span>v0.1.0</span></div>
        </aside>

        <main className="main-area">
          <div className="editor-toolbar">
            <div className="file-tab"><FileCode2 size={15}/> {activeFile}<span className="unsaved">●</span></div>
            <div className="editor-actions">
              <span className="language-label">Rust</span>
              <button className="toolbar-button" onClick={saveFile}>Zapisz <span className="shortcut">Ctrl S</span></button>
              <button className="run-button" onClick={compileProgram} disabled={compiling}><Play size={14} fill="currentColor"/> {compiling ? "Kompiluję…" : "Kompiluj"}</button>
              <button className="deploy-button" onClick={uploadProgram} disabled={uploading || !connectedHub}><Upload size={14}/> {uploading ? "Wgrywam…" : "Wgraj na hub"}</button>
            </div>
          </div>
          <div className="editor-wrap">
            <Editor
              height="100%"
              language="rust"
              theme="vs-dark"
              value={code}
              onChange={(value) => setCode(value ?? "")}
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
              <button className={tab === "logs" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("logs")}><Activity size={14}/> Logi huba</button>
              <button className={tab === "problems" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("problems")}><Radio size={14}/> Problemy <span className="count">0</span></button>
              <button className="clear-button" onClick={() => setLogs([])}>Wyczyść</button>
            </div>
            <div className="console">
              {tab === "problems" ? <div className="empty-state">Brak zgłoszonych problemów.</div> :
                logs.map((log, i) => <div className={`log-line ${log.kind}`} key={i}><span className="log-prefix">{log.kind === "success" ? "✓" : log.kind === "warn" ? "!" : "›"}</span>{log.text}</div>)}
              {tab === "logs" && <div className="empty-state">ConsoleNotification, status programu i postęp uploadu pojawiają się tutaj po połączeniu BLE.</div>}
            </div>
          </div>
          <footer className="statusbar"><div><span className="dot green"/> Gotowy</div><div>Ln {lineCount}, Col 1 <span className="status-sep"/> UTF-8 <span className="status-sep"/> Rust</div></footer>
        </main>
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")).render(<App />);
