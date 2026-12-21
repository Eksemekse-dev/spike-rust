import React, { useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import * as monaco from "monaco-editor/esm/vs/editor/editor.api";
import "monaco-editor/esm/vs/basic-languages/rust/rust.contribution";
import editorWorker from "monaco-editor/esm/vs/editor/editor.worker?worker";
import Editor, { loader } from "@monaco-editor/react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity, Bluetooth, Cable, ChevronDown, CircleHelp, Code2, Cpu,
  Download, FileCode2, FilePlus2, Folder, FolderPlus, HardDriveUpload, Play, Plus, Radio,
  Square, Terminal, Upload, Usb, Zap
} from "lucide-react";
import "./style.css";

self.MonacoEnvironment = {
  getWorker() {
    return new editorWorker();
  }
};
loader.config({ monaco });

const TEMPLATES = [
  {
    name: "Heartbeat & Matryca 5x5",
    code: `// SpikeRust — natywny kod maszynowy SPRB (STM32F413 Cortex-M4F, bez MicroPythona)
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
}
`
  },
  {
    name: "Patrol z czujnikiem siły",
    code: `// Przykład: Patrol z czujnikiem siły i diodami 5x5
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
}
`
  },
  {
    name: "Test silników A+B",
    code: `// Test natywnego sterowania silnikami A i B (STM32 TIM1 PWM)
fn main() {
    hub::log("Test silnikow A i B");
    light::pixel(0, 0, 10);
    light::pixel(4, 0, 10);
    motor::run(Port::A, 75);
    motor::run(Port::B, -75);
    sleep_ms(1000);
    motor::stop(Port::A);
    motor::stop(Port::B);
    light::clear();
}
`
  }
];

function App() {
  const [templateIdx, setTemplateIdx] = useState(0);
  const [code, setCode] = useState(TEMPLATES[0].code);
  const [compiled, setCompiled] = useState(null);
  const [compiling, setCompiling] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [flashing, setFlashing] = useState(false);
  const [flashProgress, setFlashProgress] = useState(null);
  const [activeFile, setActiveFile] = useState("main.rs");
  const [workspaceFiles, setWorkspaceFiles] = useState([]);
  const [tab, setTab] = useState("terminal");
  const [hubs, setHubs] = useState([]);
  const [usbHubs, setUsbHubs] = useState([]);
  const [selectedUsbId, setSelectedUsbId] = useState(null);
  const [fwInfo, setFwInfo] = useState(null);
  const [scanning, setScanning] = useState(false);
  const [scanningUsb, setScanningUsb] = useState(false);
  const [connectedHub, setConnectedHub] = useState(null);
  const [problems, setProblems] = useState([]);
  const [logs, setLogs] = useState([
    { kind: "muted", scope: "ide", text: "SpikeRust Studio 0.2.0 — natywny kompilator SPRB i flasher USB DFU (bez MicroPythona)" },
    { kind: "info", scope: "ide", text: "Edytor gotowy. Podłącz hub w trybie DFU (przytrzymaj Bluetooth + podłącz USB) i kliknij „Wykryj USB / DFU”." }
  ]);
  const saveRef = useRef(null);

  const lineCount = useMemo(() => code.split("\n").length, [code]);
  const selectedUsb = useMemo(
    () => usbHubs.find((u) => u.id === selectedUsbId) || usbHubs.find((u) => u.dfu_ready) || usbHubs[0] || null,
    [usbHubs, selectedUsbId]
  );

  const addLog = (text, kind = "info", scope = "ide") =>
    setLogs((old) => [...old, { text, kind, scope }]);

  const addProblem = (source, message) =>
    setProblems((old) => [...old, { source, message }]);

  const refreshWorkspace = async () => {
    const entries = await invoke("workspace_list");
    setWorkspaceFiles(entries);
    return entries;
  };

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        let entries = await invoke("workspace_list");
        if (!entries.some((entry) => entry.path === "main.rs" && !entry.is_dir)) {
          await invoke("workspace_write_file", { path: "main.rs", content: TEMPLATES[0].code });
          entries = await invoke("workspace_list");
        }
        const initialCode = await invoke("workspace_read_file", { path: "main.rs" });
        if (!cancelled) {
          setWorkspaceFiles(entries);
          setCode(initialCode);
        }
      } catch (error) {
        if (!cancelled) addLog(`Nie udało się otworzyć workspace: ${String(error)}`, "warn", "ide");
      }
    })();
    return () => { cancelled = true; };
  }, []);

  const openWorkspaceFile = async (path) => {
    try {
      const content = await invoke("workspace_read_file", { path });
      setCode(content);
      setActiveFile(path);
      setCompiled(null);
      setTab("terminal");
      addLog(`Otwarto ${path}`, "info", "ide");
    } catch (error) {
      addLog(`Nie można otworzyć ${path}: ${String(error)}`, "warn", "ide");
    }
  };

  const createWorkspaceFile = async () => {
    const path = window.prompt("Ścieżka nowego pliku (np. scripts/test.rs):", "scripts/new.rs");
    if (!path) return;
    try {
      await invoke("workspace_create_entry", { path, isDir: false });
      await invoke("workspace_write_file", { path, content: "fn main() {\n    hub::log(\"New script\");\n}\n" });
      await refreshWorkspace();
      await openWorkspaceFile(path);
    } catch (error) {
      addLog(`Nie można utworzyć pliku: ${String(error)}`, "warn", "ide");
    }
  };

  const createWorkspaceFolder = async () => {
    const path = window.prompt("Ścieżka nowego folderu:", "scripts/new-folder");
    if (!path) return;
    try {
      await invoke("workspace_create_entry", { path, isDir: true });
      await refreshWorkspace();
      addLog(`Utworzono folder ${path}`, "success", "ide");
    } catch (error) {
      addLog(`Nie można utworzyć folderu: ${String(error)}`, "warn", "ide");
    }
  };

  useEffect(() => {
    invoke("get_embedded_firmware_info")
      .then((info) => setFwInfo(info))
      .catch((e) => addLog(`Błąd odczytu info firmware: ${String(e)}`, "warn", "ide"));

    const stops = [];
    listen("hub-console-log", (event) => addLog(String(event.payload), "muted", "hub"))
      .then((stop) => stops.push(stop));
    listen("hub-upload-progress", (event) => {
      const p = event.payload;
      addLog(`[BLE ${p.sent_chunks}/${p.total_chunks}] ${p.sent_bytes}/${p.total_bytes} B`, "info", "hub");
    }).then((stop) => stops.push(stop));
    listen("hub-upload-finished", (event) => {
      const result = event.payload;
      addLog(
        `Wgrano ${result.filename} do slotu ${result.slot} (${result.bytes_uploaded} B)${result.started ? " i uruchomiono" : ""}.`,
        "success",
        "hub"
      );
    }).then((stop) => stops.push(stop));
    listen("hub-flash-progress", (event) => {
      const ev = event.payload;
      setFlashProgress(ev);
      if (ev.stage === "erase" || ev.stage === "manifest" || ev.current === ev.total) {
        addLog(`[DFU] ${ev.message}`, "info", "hub");
      }
    }).then((stop) => stops.push(stop));
    listen("hub-program-flow", (event) => {
      const action = Number(event.payload) === 0 ? "uruchomiony" : "zatrzymany";
      addLog(`[BLE] Hub zgłosił: program ${action}.`, "info", "hub");
    }).then((stop) => stops.push(stop));

    const onKeyDown = (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        saveRef.current?.();
      }
    };
    window.addEventListener("keydown", onKeyDown);

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      stops.forEach((stop) => stop());
    };
  }, []);

  const loadTemplate = (idx) => {
    const nextIdx = idx % TEMPLATES.length;
    const t = TEMPLATES[nextIdx];
    setTemplateIdx(nextIdx);
    setCode(t.code);
    setCompiled(null);
    setActiveFile("main.rs");
    invoke("workspace_write_file", { path: "main.rs", content: t.code })
      .then(() => refreshWorkspace())
      .catch((error) => addLog(`Nie zapisano szablonu: ${String(error)}`, "warn", "ide"));
    addLog(`Załadowano szablon: ${t.name}`, "info", "ide");
  };

  const scanUsbDevices = async () => {
    setScanningUsb(true);
    addLog("Skanowanie USB pod kątem LEGO SPIKE Prime (DFU 0694:0008 / STM32 0483:DF11)…", "info", "hub");
    try {
      const list = await invoke("scan_usb_devices");
      setUsbHubs(list);
      if (list.length === 0) {
        addLog("Nie wykryto urządzenia LEGO na USB. Tryb DFU służy do wgrywania firmware; normalne programowanie wymaga działającego transportu BLE/USB w firmware.", "warn", "hub");
      } else {
        const ready = list.find((d) => d.dfu_ready) || list[0];
        setSelectedUsbId(ready.id);
        list.forEach((d) => {
          addLog(
            `USB ${d.vendor_id.toString(16).padStart(4, "0")}:${d.product_id.toString(16).padStart(4, "0")} (rev 0x${d.bcd_device.toString(16).padStart(4, "0")}, BL ${d.bootloader_kb} KB @ ${d.firmware_base}) — ${d.name} [${d.mode}]. ${d.hint}`,
            d.dfu_ready && d.winusb_ok ? "success" : "warn",
            "hub"
          );
          if (d.dfu_ready && !d.winusb_ok) {
            addProblem("Sterownik USB Windows", d.hint);
          }
        });
      }
    } catch (error) {
      const msg = String(error);
      addLog(`Błąd skanowania USB: ${msg}`, "warn", "hub");
      addProblem("USB", msg);
    } finally {
      setScanningUsb(false);
    }
  };

  const compileProgram = async () => {
    setCompiling(true);
    try {
      const res = await invoke("compile_source", { source: code });
      setCompiled(res);
      addLog(
        `Skompilowano natywny plik SPRB: ${res.size_bytes} B (${res.instruction_count} instrukcji maszynowych, pula stałych ${res.const_pool_bytes} B, CRC32 0x${res.crc32.toString(16).padStart(8, "0")}).`,
        "success",
        "ide"
      );
      return res;
    } catch (error) {
      const msg = String(error);
      addLog(`Błąd kompilacji SpikeRust: ${msg}`, "warn", "ide");
      addProblem("Kompilator SPRB", msg);
      throw error;
    } finally {
      setCompiling(false);
    }
  };

  const flashFirmware = async () => {
    setFlashing(true);
    setFlashProgress({ stage: "erase", current: 0, total: 100, message: "Przygotowanie DFU…" });
    addLog("Rozpoczynam wgrywanie natywnego firmware spikerust-hub (zgodnego z mboot LEGO) przez USB DFU…", "info", "hub");
    try {
      const res = await invoke("flash_embedded_firmware", {
        deviceId: selectedUsb?.dfu_ready ? selectedUsb.id : null
      });
      addLog(
        `Gotowe! Wgrano ${res.bytes_flashed} B natywnego firmware pod ${res.flash_address}. Hub wykonał reset — środkowy przycisk powinien zaświecić na zielono.`,
        "success",
        "hub"
      );
      setFlashProgress(null);
    } catch (error) {
      const msg = String(error);
      addLog(`Wgrywanie DFU nie powiodło się: ${msg}`, "warn", "hub");
      addProblem("USB DFU", msg);
    } finally {
      setFlashing(false);
    }
  };

  const flashProgramUsb = async () => {
    setFlashing(true);
    setFlashProgress({ stage: "erase", current: 0, total: 100, message: "Kompilacja i zapis SPRB do Flash…" });
    try {
      const res = compiled || await compileProgram();
      const bytes = await invoke("flash_user_program_usb", {
        deviceId: selectedUsb?.dfu_ready ? selectedUsb.id : null,
        program: res.binary
      });
      addLog(`Wgrano natywny program użytkownika (${bytes} B @ 0x08080000) do Flash huba i zrestartowano hub!`, "success", "hub");
      setFlashProgress(null);
    } catch (error) {
      const msg = String(error);
      addLog(`Wgrywanie programu USB nie powiodło się: ${msg}`, "warn", "hub");
      addProblem("Program USB DFU", msg);
    } finally {
      setFlashing(false);
    }
  };

  const exportFirmware = async () => {
    try {
      const path = await invoke("export_embedded_dfu", { filename: "spikerust-hub.dfu" });
      addLog(`Zapisano obraz firmware DfuSe na dysku: ${path}`, "success", "ide");
    } catch (error) {
      addLog(`Nie udało się wyeksportować DFU: ${String(error)}`, "warn", "ide");
    }
  };

  const scanHubs = async () => {
    setScanning(true);
    addLog("Skanowanie BLE w poszukiwaniu SPIKE Prime…", "info", "hub");
    try {
      const devices = await invoke("scan_hubs");
      setHubs(devices);
      if (devices.length === 0) {
        addLog("Nie znaleziono huba BLE. Sprawdź Bluetooth lub użyj USB DFU.", "warn", "hub");
      } else {
        addLog(`Wykryto ${devices.length} hub(y) BLE SPIKE Prime.`, "success", "hub");
      }
    } catch (error) {
      const msg = String(error);
      addLog(msg, "warn", "hub");
      addProblem("BLE", msg);
    } finally {
      setScanning(false);
    }
  };

  const connectHub = async (hub) => {
    addLog(`Łączenie BLE z ${hub.name}…`, "info", "hub");
    try {
      const info = await invoke("connect_hub", { id: hub.id });
      setConnectedHub(hub);
      addLog(
        `Połączono z ${hub.name}. Firmware ${info.firmware_major}.${info.firmware_minor}.${info.firmware_build}; max chunk ${info.max_chunk_size} B.`,
        "success",
        "hub"
      );
    } catch (error) {
      addLog(String(error), "warn", "hub");
    }
  };

  const disconnectHub = async () => {
    try {
      await invoke("disconnect_hub");
      setConnectedHub(null);
      addLog("Rozłączono hub BLE.", "success", "hub");
    } catch (error) {
      addLog(String(error), "warn", "hub");
    }
  };

  const uploadProgram = async () => {
    if (!connectedHub) {
      addLog("Brak połączenia BLE — kliknij „Wykryj huby BLE” po lewej stronie lub wgraj po kablu przez „Wgraj program USB”.", "warn", "hub");
      return;
    }
    setUploading(true);
    try {
      const res = compiled || await compileProgram();
      await invoke("upload_program", {
        filename: activeFile.split("/").pop().replace(/\.rs$/i, ".sprb"),
        slot: 0,
        program: res.binary,
        startAfterUpload: true
      });
    } catch (error) {
      addLog(`Upload BLE nie powiódł się: ${String(error)}`, "warn", "hub");
    } finally {
      setUploading(false);
    }
  };

  const controlProgram = async (start) => {
    if (!connectedHub) {
      addLog("Najpierw połącz hub przez Bluetooth LE.", "warn", "hub");
      return;
    }
    try {
      await invoke("control_program", { slot: 0, start });
      addLog(start ? "[BLE] Wysłano polecenie START slotu 0." : "[BLE] Wysłano polecenie STOP slotu 0.", "success", "hub");
    } catch (error) {
      addLog(`Błąd sterowania programem BLE: ${String(error)}`, "warn", "hub");
    }
  };

  const saveFile = async () => {
    try {
      await invoke("workspace_write_file", { path: activeFile, content: code });
      await refreshWorkspace();
      addLog(`Zapisano ${activeFile} w workspace`, "success", "ide");
      if (compiled) {
        const binPath = await invoke("export_binary_file", { filename: "main.sprb", data: compiled.binary });
        addLog(`Zapisano binarkę natywną main.sprb -> ${binPath}`, "success", "ide");
      }
    } catch (error) {
      addLog(String(error), "warn", "ide");
    }
  };
  saveRef.current = saveFile;

  const openDisasm = async () => {
    setActiveFile("main.sprb");
    setTab("disasm");
    if (!compiled) {
      try {
        await compileProgram();
      } catch {
        // Error logged to terminal & problems
      }
    }
  };

  const usbReady = Boolean(selectedUsb?.dfu_ready);
  const usbDetected = Boolean(selectedUsb);
  const flashPercent = flashProgress?.total ? Math.round((flashProgress.current * 100) / flashProgress.total) : 0;
  const displayedLogs = tab === "logs" ? logs.filter((l) => l.scope === "hub") : logs;

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand">
          <div className="brand-mark"><Zap size={19} fill="currentColor" /></div>
          <span>spike<span className="brand-accent">rust</span></span>
          <span className="studio-tag">NATIVE STUDIO</span>
        </div>
        <button
          className="project-label"
          onClick={() => loadTemplate(templateIdx + 1)}
          title="Kliknij, aby przełączyć szablon projektu"
        >
          <Folder size={15}/> {TEMPLATES[templateIdx].name} <ChevronDown size={14}/>
        </button>
        <div className="top-actions">
          <div className="connection-pill">
            <span className={`dot ${usbReady ? "green" : connectedHub ? "green" : "gray"}`}/>
            {usbReady ? `USB DFU: ${selectedUsb.name}` : usbDetected ? `USB: ${selectedUsb.name} (tryb aplikacji)` : connectedHub ? `BLE: ${connectedHub.name}` : "Hub niepodłączony"}
          </div>
          <button className="icon-button" title="Eksportuj wbudowany firmware .dfu" onClick={exportFirmware}>
            <Download size={17}/>
          </button>
        </div>
      </header>

      <div className="workspace">
        <aside className="sidebar">
          <div className="side-heading">
            EKSPLORATOR
            <span style={{ display: "flex", gap: 5 }}>
              <button className="icon-mini" title="Nowy plik" onClick={createWorkspaceFile}>
                <FilePlus2 size={15}/>
              </button>
              <button className="icon-mini" title="Nowy folder" onClick={createWorkspaceFolder}>
                <FolderPlus size={15}/>
              </button>
            </span>
          </div>
          <div className="tree-root"><Folder size={15} className="folder-icon"/> spike-native-project</div>
          {workspaceFiles.map((entry) => (
            <button
              key={entry.path}
              className={!entry.is_dir && activeFile === entry.path ? "tree-file selected" : "tree-file"}
              style={{ paddingLeft: `${18 + entry.path.split("/").length * 9}px` }}
              onClick={() => !entry.is_dir && openWorkspaceFile(entry.path)}
              disabled={entry.is_dir}
            >
              {entry.is_dir ? <Folder size={14}/> : <FileCode2 size={14}/>}
              {entry.name}
              {!entry.is_dir && activeFile === entry.path ? <span className="file-dot"/> : null}
            </button>
          ))}

          <div className="side-divider"/>
          <div className="side-heading">FIRMWARE &amp; HUB</div>
          <div className="device-card">
            <div className="device-icon"><Cpu size={21}/></div>
            <div>
              <strong>{fwInfo ? fwInfo.name : "spikerust-hub"}</strong>
              <small>{fwInfo ? `${fwInfo.bin_bytes} B · BL 32K/64K` : "STM32F413 Cortex-M4F"}</small>
            </div>
            <span className={`dot ${usbDetected ? "green" : "gray"}`}/>
          </div>

          <div className="transport-row">
            <Usb size={15}/>
            <span>USB</span>
            <span className="status-text">
              {usbReady ? (selectedUsb?.winusb_ok ? `DFU · WinUSB (${selectedUsb.bootloader_kb}K)` : "DFU · brak WinUSB") : selectedUsb ? selectedUsb.mode : "Niepodłączono"}
            </span>
          </div>
          <div className="transport-row">
            <Bluetooth size={15}/>
            <span>Bluetooth LE</span>
            <span className="status-text">{connectedHub ? "Połączono" : "Niepodłączono"}</span>
          </div>

          <button className="outline-button connect-button" onClick={scanUsbDevices} disabled={scanningUsb}>
            <Usb size={15}/> {scanningUsb ? "Skanuję USB…" : "Wykryj USB / DFU"}
          </button>
          <button className="flash-button" onClick={flashFirmware} disabled={flashing}>
            <HardDriveUpload size={15}/> {flashing ? `Wgrywam ${flashPercent}%…` : "Wgraj wbudowany firmware"}
          </button>
          {flashProgress && flashing && (
            <div className="flash-progress-wrap">
              <div className="flash-progress-bar" style={{ width: `${flashPercent}%` }} />
            </div>
          )}
          <button className="outline-button connect-button" onClick={scanHubs} disabled={scanning}>
            <Cable size={15}/> {scanning ? "Skanuję BLE…" : "Wykryj huby BLE"}
          </button>

          {usbHubs.map((u) => (
            <button
              className={selectedUsb?.id === u.id ? "resource-link active-device" : "resource-link"}
              key={u.id}
              onClick={() => { setSelectedUsbId(u.id); addLog(`Wybrano USB: ${u.name} (BL ${u.bootloader_kb} KB @ ${u.firmware_base})`, "info", "hub"); }}
            >
              <Usb size={14}/>{u.name} · {u.winusb_ok ? `${u.bootloader_kb}K OK` : u.mode}
            </button>
          ))}
          {hubs.map((hub) => (
            <button className="resource-link" key={hub.id} onClick={() => connectHub(hub)}>
              <Bluetooth size={14}/>{hub.name} · {hub.rssi ?? "?"} dBm · Połącz
            </button>
          ))}
          {connectedHub && (
            <>
              <button className="resource-link" onClick={() => controlProgram(true)}><Play size={14}/> Uruchom slot 0 (BLE)</button>
              <button className="resource-link" onClick={() => controlProgram(false)}><Square size={14}/> Zatrzymaj slot 0 (BLE)</button>
              <button className="resource-link" onClick={disconnectHub}>Rozłącz {connectedHub.name}</button>
            </>
          )}

          <div className="side-divider"/>
          <div className="side-heading">NARZĘDZIA</div>
          <button className="resource-link" onClick={() => loadTemplate(1)}><Code2 size={15}/> Załaduj przykład: Patrol</button>
          <button className="resource-link" onClick={() => loadTemplate(2)}><Code2 size={15}/> Załaduj przykład: Silniki</button>
          <button className="resource-link" onClick={exportFirmware}><Download size={15}/> Zapisz spikerust-hub.dfu</button>
          <button className="resource-link" onClick={() => {
            setTab("terminal");
            addLog("Składnia: hub::log, hub::log_var, motor::run/stop, sensor::{distance_mm, force_n, color, reflection}, light::{write, pixel, clear}, sleep_ms, let, +=/-=, for, loop, if, break.", "info", "ide");
          }}>
            <CircleHelp size={15}/> Składnia SpikeRust
          </button>
          <div className="sidebar-bottom"><span className="tiny-orb"/> Native ARMv7E-M <span>v0.2.0</span></div>
        </aside>

        <main className="main-area">
          <div className="editor-toolbar">
            <div className="file-tab"><FileCode2 size={15}/> {activeFile}<span className="unsaved">●</span></div>
            <div className="editor-actions">
              <span className="language-label">SpikeRust Native (SPRB)</span>
              <button className="toolbar-button" onClick={saveFile}>Zapisz <span className="shortcut">Ctrl S</span></button>
              <button className="run-button" onClick={compileProgram} disabled={compiling}>
                <Play size={14} fill="currentColor"/> {compiling ? "Kompiluję…" : "Kompiluj (SPRB)"}
              </button>
              <button className="deploy-button" onClick={flashProgramUsb} disabled={flashing}>
                <HardDriveUpload size={14}/> Wgraj program USB
              </button>
              <button className="deploy-button" onClick={uploadProgram} disabled={uploading}>
                <Upload size={14}/> {uploading ? "Wysyłam…" : "Wgraj BLE"}
              </button>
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
              <button className={tab === "terminal" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("terminal")}>
                <Terminal size={14}/> Terminal
              </button>
              <button className={tab === "disasm" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("disasm")}>
                <Code2 size={14}/> Kod natywny SPRB
              </button>
              <button className={tab === "logs" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("logs")}>
                <Activity size={14}/> Logi huba
              </button>
              <button className={tab === "problems" ? "panel-tab active" : "panel-tab"} onClick={() => setTab("problems")}>
                <Radio size={14}/> Problemy <span className="count">{problems.length}</span>
              </button>
              <button className="clear-button" onClick={() => { setLogs([]); setProblems([]); }}>Wyczyść</button>
            </div>
            <div className="console">
              {tab === "problems" ? (
                problems.length === 0 ? (
                  <div className="empty-state">Brak zgłoszonych problemów.</div>
                ) : (
                  problems.map((p, i) => (
                    <div className="log-line warn" key={i}><span className="log-prefix">!</span>[{p.source}] {p.message}</div>
                  ))
                )
              ) : tab === "disasm" ? (
                compiled ? (
                  <pre className="disasm-view">{compiled.disassembly}</pre>
                ) : (
                  <div className="empty-state">Kliknij „Kompiluj (SPRB)”, aby zobaczyć natywne instrukcje maszynowe zamiast MicroPythona.</div>
                )
              ) : displayedLogs.length === 0 ? (
                <div className="empty-state">Brak wpisów w tej zakładce.</div>
              ) : (
                displayedLogs.map((log, i) => (
                  <div className={`log-line ${log.kind}`} key={i}>
                    <span className="log-prefix">{log.kind === "success" ? "✓" : log.kind === "warn" ? "!" : "›"}</span>
                    {log.text}
                  </div>
                ))
              )}
            </div>
          </div>

          <footer className="statusbar">
            <div><span className="dot green"/> Natywny tryb STM32F413 (zero MicroPythona)</div>
            <div>Ln {lineCount}, Col 1 <span className="status-sep"/> UTF-8 <span className="status-sep"/> SpikeRust Native</div>
          </footer>
        </main>
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")).render(<App />);
