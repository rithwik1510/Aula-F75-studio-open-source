import { invoke } from "@tauri-apps/api/core";
import { listen, TauriEvent } from "@tauri-apps/api/event";
import { open, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowDown,
  ArrowUp,
  Check,
  CircleStop,
  Copy,
  Download,
  Eraser,
  FilePlus2,
  Info,
  Keyboard,
  Layers3,
  Paintbrush,
  Palette,
  Radio,
  RefreshCw,
  RotateCcw,
  Save,
  SlidersHorizontal,
  Sparkles,
  SunMedium,
  Trash2,
  Upload,
  WandSparkles,
  X,
  Zap,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { KeyboardCanvas } from "./components/KeyboardCanvas";
import { F75_GEOMETRY } from "./data/f75Geometry";
import type {
  ConnectionState,
  DeviceSnapshot,
  FnAction,
  FnLayerSnapshot,
  LightingProfile,
  LightingEffect,
  ProfileDraft,
  ProfileScene,
  PowerPolicy,
} from "./types";

type FnActionOption = {
  id: string;
  label: string;
  group: string;
  action: Exclude<FnAction, { kind: "opaque" }>;
};

const fnActionOptions: FnActionOption[] = [
  {
    id: "disabled",
    label: "Disabled",
    group: "Safety",
    action: { kind: "disabled" },
  },
  ...Array.from({ length: 26 }, (_, index) => ({
    id: `key-${4 + index}`,
    label: String.fromCharCode(65 + index),
    group: "Letters",
    action: { kind: "keyboard" as const, modifiers: 0, usage: 4 + index },
  })),
  ...[
    ["Escape", 0x29],
    ["Tab", 0x2b],
    ["Space", 0x2c],
    ["Enter", 0x28],
    ["Backspace", 0x2a],
    ["Delete", 0x4c],
    ["Print Screen", 0x46],
    ["Arrow up", 0x52],
    ["Arrow down", 0x51],
    ["Arrow left", 0x50],
    ["Arrow right", 0x4f],
  ].map(([label, usage]) => ({
    id: `key-${usage}`,
    label: String(label),
    group: "Keyboard",
    action: { kind: "keyboard" as const, modifiers: 0, usage: Number(usage) },
  })),
  {
    id: "shortcut-alt-tab",
    label: "Alt + Tab",
    group: "Shortcuts",
    action: { kind: "keyboard", modifiers: 0x04, usage: 0x2b },
  },
  {
    id: "shortcut-win-e",
    label: "Win + E",
    group: "Shortcuts",
    action: { kind: "keyboard", modifiers: 0x08, usage: 0x08 },
  },
  ...[
    ["Previous track", 0x00b6],
    ["Play / pause", 0x00cd],
    ["Next track", 0x00b5],
    ["Mute", 0x00e2],
    ["Volume down", 0x00ea],
    ["Volume up", 0x00e9],
  ].map(([label, usage]) => ({
    id: `consumer-${usage}`,
    label: String(label),
    group: "Media",
    action: { kind: "consumer" as const, usage: Number(usage) },
  })),
];

function fnActionId(action: FnAction) {
  if (action.kind === "disabled") return "disabled";
  if (action.kind === "keyboard") {
    const shortcut = fnActionOptions.find(
      (option) =>
        option.action.kind === "keyboard" &&
        option.action.modifiers === action.modifiers &&
        option.action.usage === action.usage,
    );
    return shortcut?.id ?? "";
  }
  if (action.kind === "consumer") return `consumer-${action.usage}`;
  return "";
}

function fnActionLabel(action: FnAction) {
  const option = fnActionOptions.find((candidate) => candidate.id === fnActionId(action));
  if (option) return option.label;
  if (action.kind === "opaque") {
    return `Firmware action 0x${action.family.toString(16).padStart(2, "0").toUpperCase()}`;
  }
  if (action.kind === "keyboard") {
    return `Keyboard usage 0x${action.usage.toString(16).padStart(2, "0").toUpperCase()}`;
  }
  return "Unknown action";
}

const presets = [
  { name: "Tangerine", color: "#FF6B3D" },
  { name: "Electric blue", color: "#3D8BFF" },
  { name: "Ultraviolet", color: "#9D5CFF" },
  { name: "Hot pink", color: "#FF4F9A" },
  { name: "Mint", color: "#48D7A3" },
  { name: "Ice", color: "#D8F3FF" },
];

const onboardEffects = [
  {
    code: 0x07,
    name: "Key-reactive wave",
    description: "A wave blooms from the key you press.",
  },
  {
    code: 0x0a,
    name: "Onboard effect 0A",
    description: "Verified firmware preset; visual name still being mapped.",
  },
  {
    code: 0x0f,
    name: "Onboard effect 0F",
    description: "Verified firmware preset; visual name still being mapped.",
  },
] as const;

const effectDetails: Record<
  LightingEffect,
  { name: string; description: string; cardCopy: string }
> = {
  solid: {
    name: "Solid colour",
    description: "One clean, consistent colour across the entire board.",
    cardCopy: "Steady",
  },
  breathe: {
    name: "Breathe",
    description: "A soft pulse that rises and falls without color shifts.",
    cardCopy: "Calm",
  },
  wave: {
    name: "Wave",
    description: "A traveling ribbon of light, coalesced for the wireless link.",
    cardCopy: "Motion",
  },
  perKey: {
    name: "Per-key painter",
    description: "Paint keys directly, drag across zones, and send one complete scene.",
    cardCopy: "Custom",
  },
};

const keyZones = [
  {
    label: "F-row",
    indices: F75_GEOMETRY.filter(
      (key) => key.label === "Esc" || /^F\d+$/.test(key.label),
    ).map((key) => key.ledIndex),
  },
  {
    label: "Numbers",
    indices: F75_GEOMETRY.filter((key) => key.y >= 79 && key.y <= 109).map(
      (key) => key.ledIndex,
    ),
  },
  {
    label: "WASD",
    indices: F75_GEOMETRY.filter((key) =>
      ["W", "A", "S", "D"].includes(key.label),
    ).map((key) => key.ledIndex),
  },
  {
    label: "Arrows",
    indices: F75_GEOMETRY.filter((key) =>
      ["←", "↑", "↓", "→"].includes(key.label),
    ).map((key) => key.ledIndex),
  },
];

function fullBoard(color: string) {
  return Object.fromEntries(
    F75_GEOMETRY.map((key) => [key.ledIndex, color]),
  ) as Record<number, string>;
}

const initialSnapshot: DeviceSnapshot = {
  state: "unavailable",
  deviceName: null,
  transport: null,
  modelId: null,
  profileRevision: null,
  liveControl: false,
  liveEffect: null,
  liveColor: null,
  onboardEffect: null,
  queuedLighting: false,
  idleStopSeconds: null,
  linkBudget: null,
  message: "Checking the receiver…",
};

const stateCopy: Record<
  ConnectionState,
  { label: string; short: string }
> = {
  connected: { label: "Connected", short: "Ready" },
  asleep: { label: "Keyboard asleep", short: "Wake it" },
  offChannel: { label: "Off wireless channel", short: "Off-channel" },
  disconnected: { label: "Receiver disconnected", short: "Not found" },
  unavailable: { label: "Unavailable", short: "Check device" },
};

function connectionGuidance(snapshot: DeviceSnapshot) {
  switch (snapshot.state) {
    case "asleep":
      return {
        title: "Wake the configuration channel",
        steps: [
          "Press any key once.",
          "Wait a moment for the wireless link.",
          "Refresh here. A queued change will apply once.",
        ],
      };
    case "offChannel":
      return {
        title: "Return to the 2.4 GHz channel",
        steps: [
          "Move the keyboard switch to 2.4G.",
          "Confirm the receiver is inserted.",
          "Press a key, then refresh.",
        ],
      };
    case "disconnected":
      return {
        title: "Connect the receiver",
        steps: [
          "Insert the AULA 2.4 GHz USB receiver.",
          "Move the keyboard switch to 2.4G.",
          "Press a key, then refresh.",
        ],
      };
    case "unavailable": {
      const endpointBusy =
        snapshot.message.toLowerCase().includes("busy") ||
        snapshot.message.toLowerCase().includes("official aula");
      return endpointBusy
        ? {
            title: "Release the receiver endpoint",
            steps: [
              "Close the official AULA software.",
              "Close any other keyboard utility.",
              "Return here and refresh.",
            ],
          }
        : {
            title: "Check this device state",
            steps: [
              "Read the device message above.",
              "Reconnect and wake the keyboard.",
              "Refresh, or export diagnostics if it repeats.",
            ],
          };
    }
    case "connected":
      return null;
  }
}

function hexToRgb(hex: string, brightness: number) {
  const scale = brightness / 100;
  return {
    red: Math.round(Number.parseInt(hex.slice(1, 3), 16) * scale),
    green: Math.round(Number.parseInt(hex.slice(3, 5), 16) * scale),
    blue: Math.round(Number.parseInt(hex.slice(5, 7), 16) * scale),
  };
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function runningInTauri() {
  return "__TAURI_INTERNALS__" in window;
}

function profilePreview(scene: ProfileScene) {
  if (scene.effect !== "perKey") {
    return scene.color;
  }
  const first = scene.keys[0]?.color ?? "#000000";
  const second =
    scene.keys.find((key) => key.color !== first)?.color ?? first;
  return `linear-gradient(135deg, ${first}, ${second})`;
}

export default function App() {
  const [color, setColor] = useState("#FF6B3D");
  const [brightness, setBrightness] = useState(82);
  const [effect, setEffect] = useState<LightingEffect>("solid");
  const [speed, setSpeed] = useState(1);
  const [perKeyColors, setPerKeyColors] = useState<Record<number, string>>(() =>
    fullBoard("#FF6B3D"),
  );
  const [snapshot, setSnapshot] = useState(initialSnapshot);
  const [busy, setBusy] = useState<
    "refresh" | "apply" | "stop" | `onboard-${number}` | null
  >(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [profilesOpen, setProfilesOpen] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const [fnLayer, setFnLayer] = useState<FnLayerSnapshot | null>(null);
  const [selectedFnKey, setSelectedFnKey] = useState(24);
  const [selectedFnAction, setSelectedFnAction] = useState("shortcut-alt-tab");
  const [fnBusy, setFnBusy] = useState<"load" | "apply" | "restore" | null>(null);
  const [fnNotice, setFnNotice] = useState<string | null>(null);
  const [profiles, setProfiles] = useState<LightingProfile[]>([]);
  const [profileName, setProfileName] = useState("My lighting");
  const [activeProfileId, setActiveProfileId] = useState<string | null>(null);
  const [profileBaseline, setProfileBaseline] = useState<string | null>(null);
  const [profileBusy, setProfileBusy] = useState<string | null>(null);
  const [profileNotice, setProfileNotice] = useState<string | null>(null);
  const [diagnosticBusy, setDiagnosticBusy] = useState(false);
  const [diagnosticNotice, setDiagnosticNotice] = useState<string | null>(null);
  const profileDialogRef = useRef<HTMLElement>(null);
  const profileOpenerRef = useRef<HTMLElement | null>(null);
  const [powerPolicy, setPowerPolicy] = useState<PowerPolicy>({
    autoStopEnabled: true,
    idleStopMinutes: 20,
  });

  const outputColor = useMemo(
    () => hexToRgb(color, brightness),
    [brightness, color],
  );
  const perKeyGroupCount = useMemo(
    () => new Set(Object.values(perKeyColors)).size,
    [perKeyColors],
  );
  const perKeyReportCount = Math.ceil(
    (F75_GEOMETRY.length + perKeyGroupCount * 4) / 14,
  );
  const currentScene = useMemo<ProfileScene>(
    () =>
      effect === "perKey"
        ? {
            effect,
            brightness,
            keys: F75_GEOMETRY.map((key) => ({
              ledIndex: key.ledIndex,
              color: perKeyColors[key.ledIndex] ?? "#000000",
            })),
          }
        : effect === "solid"
          ? { effect, color, brightness }
          : { effect, color, brightness, speed },
    [brightness, color, effect, perKeyColors, speed],
  );
  const currentProfileFingerprint = JSON.stringify({
    scene: currentScene,
    powerPolicy,
  });
  const profileIsDirty =
    activeProfileId !== null &&
    profileBaseline !== null &&
    profileBaseline !== currentProfileFingerprint;

  const paintKeys = (indices: number[], nextColor = color) => {
    const existingColors = new Set(Object.values(perKeyColors));
    if (!existingColors.has(nextColor) && existingColors.size >= 12) {
      setActionError(
        "This scene already uses 12 color groups. Reuse a color or fill a zone first.",
      );
      return;
    }

    setActionError(null);
    setPerKeyColors((current) => {
      const next = { ...current };
      for (const index of indices) {
        next[index] = nextColor;
      }
      return next;
    });
  };

  const refreshDevice = async (background = false) => {
    if (!background) {
      setBusy("refresh");
      setActionError(null);
    }
    if (!runningInTauri()) {
      setSnapshot({
        ...initialSnapshot,
        message: "Browser preview. Run `npm run dev` for real HID controls.",
      });
      if (!background) {
        setBusy(null);
      }
      return;
    }

    try {
      setSnapshot(await invoke<DeviceSnapshot>("get_device_snapshot"));
    } catch (error) {
      if (!background) {
        setActionError(errorMessage(error));
      }
    } finally {
      if (!background) {
        setBusy(null);
      }
    }
  };

  const refreshProfiles = async () => {
    if (!runningInTauri()) {
      return;
    }
    try {
      setProfiles(await invoke<LightingProfile[]>("list_profiles"));
    } catch (error) {
      setActionError(errorMessage(error));
    }
  };

  useEffect(() => {
    void refreshDevice();
    void refreshProfiles();
    if (runningInTauri()) {
      void invoke<PowerPolicy>("get_power_policy")
        .then(setPowerPolicy)
        .catch((error) => setActionError(errorMessage(error)));
    }
  }, []);

  useEffect(() => {
    if (!runningInTauri()) {
      return;
    }
    const monitor = window.setInterval(() => {
      void refreshDevice(true);
    }, 2500);
    return () => window.clearInterval(monitor);
  }, []);

  useEffect(() => {
    if (!runningInTauri()) {
      return;
    }
    let unlistenSuspend: (() => void) | undefined;
    let unlistenResume: (() => void) | undefined;
    void listen(TauriEvent.WINDOW_SUSPENDED, () => {
      void invoke<DeviceSnapshot>("suspend_live_control")
        .then(setSnapshot)
        .catch((error) => setActionError(errorMessage(error)));
    }).then((unlisten) => {
      unlistenSuspend = unlisten;
    });
    void listen(TauriEvent.WINDOW_RESUMED, () => {
      void refreshDevice(true);
    }).then((unlisten) => {
      unlistenResume = unlisten;
    });
    return () => {
      unlistenSuspend?.();
      unlistenResume?.();
    };
  }, []);

  useEffect(() => {
    if (!profilesOpen) {
      return;
    }
    profileOpenerRef.current = document.activeElement as HTMLElement | null;
    const dialog = profileDialogRef.current;
    const focusableSelector =
      'button:not(:disabled), input:not(:disabled), [href], [tabindex]:not([tabindex="-1"])';
    const focusable = () =>
      Array.from(dialog?.querySelectorAll<HTMLElement>(focusableSelector) ?? []);
    window.requestAnimationFrame(() => focusable()[0]?.focus());

    const containDialogFocus = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setProfilesOpen(false);
        return;
      }
      if (event.key !== "Tab") {
        return;
      }
      const controls = focusable();
      if (controls.length === 0) {
        event.preventDefault();
        dialog?.focus();
        return;
      }
      const first = controls[0];
      const last = controls[controls.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    window.addEventListener("keydown", containDialogFocus);
    return () => {
      window.removeEventListener("keydown", containDialogFocus);
      profileOpenerRef.current?.focus();
    };
  }, [profilesOpen]);

  useEffect(() => {
    if (!keysOpen) return;
    const closeOnEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setKeysOpen(false);
      }
    };
    window.addEventListener("keydown", closeOnEscape);
    return () => window.removeEventListener("keydown", closeOnEscape);
  }, [keysOpen]);

  const applyEffect = async () => {
    setBusy("apply");
    setActionError(null);
    try {
      const intent =
        effect === "perKey"
          ? {
              effect,
              keys: F75_GEOMETRY.map((key) => ({
                ledIndex: key.ledIndex,
                ...hexToRgb(perKeyColors[key.ledIndex] ?? "#000000", brightness),
              })),
            }
          : {
              effect,
              ...outputColor,
              ...(effect === "solid" ? {} : { speed }),
            };
      const next = await invoke<DeviceSnapshot>("apply_lighting", { intent });
      setSnapshot(next);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setBusy(null);
    }
  };

  const stopLiveControl = async () => {
    setBusy("stop");
    setActionError(null);
    try {
      setSnapshot(await invoke<DeviceSnapshot>("stop_live_control"));
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setBusy(null);
    }
  };

  const applyOnboardEffect = async (code: number) => {
    setBusy(`onboard-${code}`);
    setActionError(null);
    try {
      setSnapshot(
        await invoke<DeviceSnapshot>("apply_onboard_effect", { code }),
      );
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setBusy(null);
    }
  };

  const loadFnLayer = async () => {
    if (!runningInTauri()) {
      setActionError("Run the Tauri desktop app to read keyboard mappings.");
      return;
    }
    setFnBusy("load");
    setActionError(null);
    setFnNotice(null);
    try {
      const layer = await invoke<FnLayerSnapshot>("get_fn_layer");
      setFnLayer(layer);
      const selected =
        layer.mappings.find((mapping) => mapping.ledIndex === selectedFnKey) ??
        layer.mappings.find((mapping) => mapping.editable);
      if (selected) {
        setSelectedFnKey(selected.ledIndex);
        setSelectedFnAction(fnActionId(selected.action));
      }
      setFnNotice(layer.message);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setFnBusy(null);
    }
  };

  const openFnEditor = () => {
    setProfilesOpen(false);
    setKeysOpen(true);
    void loadFnLayer();
  };

  const selectFnKey = (ledIndex: number) => {
    setSelectedFnKey(ledIndex);
    const mapping = fnLayer?.mappings.find((candidate) => candidate.ledIndex === ledIndex);
    setSelectedFnAction(mapping ? fnActionId(mapping.action) : "");
    setFnNotice(null);
  };

  const applyFnAction = async () => {
    const option = fnActionOptions.find((candidate) => candidate.id === selectedFnAction);
    if (!option) {
      setActionError("Choose a supported action first.");
      return;
    }
    setFnBusy("apply");
    setActionError(null);
    setFnNotice(null);
    try {
      const layer = await invoke<FnLayerSnapshot>("apply_fn_mapping", {
        intent: { ledIndex: selectedFnKey, action: option.action },
      });
      setFnLayer(layer);
      setFnNotice(layer.message);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setFnBusy(null);
    }
  };

  const restoreFnLayer = async () => {
    if (!window.confirm("Restore the complete saved Fn-layer backup?")) return;
    setFnBusy("restore");
    setActionError(null);
    setFnNotice(null);
    try {
      const layer = await invoke<FnLayerSnapshot>("restore_fn_layer");
      setFnLayer(layer);
      const selected = layer.mappings.find(
        (mapping) => mapping.ledIndex === selectedFnKey,
      );
      if (selected) setSelectedFnAction(fnActionId(selected.action));
      setFnNotice(layer.message);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setFnBusy(null);
    }
  };

  const canLeaveProfile = () =>
    !profileIsDirty ||
    window.confirm("Discard the unsaved changes to this profile?");

  const loadProfile = (profile: LightingProfile) => {
    if (!canLeaveProfile()) {
      return;
    }
    const { scene } = profile;
    setEffect(scene.effect);
    setBrightness(scene.brightness);
    if (scene.effect === "perKey") {
      setPerKeyColors(
        Object.fromEntries(scene.keys.map((key) => [key.ledIndex, key.color])),
      );
    } else {
      setColor(scene.color);
      if (scene.effect !== "solid") {
        setSpeed(scene.speed);
      }
    }
    setActiveProfileId(profile.id);
    setProfileName(profile.name);
    if (profile.powerPolicy) {
      void updatePowerPolicy(profile.powerPolicy);
    }
    setProfileBaseline(
      JSON.stringify({
        scene,
        powerPolicy: profile.powerPolicy ?? powerPolicy,
      }),
    );
    setProfileNotice(`Loaded ${profile.name}. Apply when you are ready.`);
    setActionError(null);
  };

  const saveCurrentProfile = async () => {
    if (!runningInTauri()) {
      return;
    }
    setProfileBusy("save");
    setActionError(null);
    setProfileNotice(null);
    try {
      const draft: ProfileDraft = {
        id: activeProfileId,
        name: profileName,
        scene: currentScene,
        powerPolicy,
      };
      const saved = await invoke<LightingProfile>("save_profile", { draft });
      setActiveProfileId(saved.id);
      setProfileName(saved.name);
      setProfileBaseline(
        JSON.stringify({
          scene: saved.scene,
          powerPolicy: saved.powerPolicy,
        }),
      );
      await refreshProfiles();
      setProfileNotice(`Saved ${saved.name} locally.`);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setProfileBusy(null);
    }
  };

  const startNewProfile = () => {
    if (!canLeaveProfile()) {
      return;
    }
    setActiveProfileId(null);
    setProfileBaseline(null);
    setProfileName("Untitled lighting");
    setProfileNotice("Ready to save a new profile from the current scene.");
    setActionError(null);
  };

  const duplicateProfile = async (profile: LightingProfile) => {
    setProfileBusy(profile.id);
    setActionError(null);
    try {
      const draft: ProfileDraft = {
        id: null,
        name: `${profile.name} copy`,
        scene: profile.scene,
        powerPolicy: profile.powerPolicy,
      };
      const copy = await invoke<LightingProfile>("save_profile", { draft });
      await refreshProfiles();
      setProfileNotice(`Duplicated as ${copy.name}.`);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setProfileBusy(null);
    }
  };

  const deleteProfile = async (profile: LightingProfile) => {
    if (!window.confirm(`Delete “${profile.name}”? This cannot be undone.`)) {
      return;
    }
    setProfileBusy(profile.id);
    setActionError(null);
    try {
      await invoke("delete_profile", { id: profile.id });
      if (activeProfileId === profile.id) {
        setActiveProfileId(null);
        setProfileBaseline(null);
      }
      await refreshProfiles();
      setProfileNotice(`Deleted ${profile.name}.`);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setProfileBusy(null);
    }
  };

  const moveProfile = async (index: number, direction: -1 | 1) => {
    const target = index + direction;
    if (target < 0 || target >= profiles.length) {
      return;
    }
    const reordered = [...profiles];
    [reordered[index], reordered[target]] = [
      reordered[target],
      reordered[index],
    ];
    setProfiles(reordered);
    try {
      await invoke("reorder_profiles", {
        ids: reordered.map((profile) => profile.id),
      });
    } catch (error) {
      setActionError(errorMessage(error));
      await refreshProfiles();
    }
  };

  const exportProfile = async (profile: LightingProfile) => {
    const path = await saveDialog({
      title: "Export lighting profile",
      defaultPath: `${profile.name.replaceAll(/[^a-z0-9-_]+/gi, "-")}.json`,
      filters: [{ name: "F75 Studio profile", extensions: ["json"] }],
    });
    if (!path) {
      return;
    }
    setProfileBusy(profile.id);
    try {
      await invoke("export_profile", { id: profile.id, path });
      setProfileNotice(`Exported ${profile.name}.`);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setProfileBusy(null);
    }
  };

  const importProfile = async () => {
    const path = await open({
      title: "Import lighting profile",
      multiple: false,
      directory: false,
      filters: [{ name: "F75 Studio profile", extensions: ["json"] }],
    });
    if (!path || Array.isArray(path)) {
      return;
    }
    setProfileBusy("import");
    try {
      const imported = await invoke<LightingProfile>("import_profile", { path });
      await refreshProfiles();
      setProfileNotice(`Imported ${imported.name}.`);
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setProfileBusy(null);
    }
  };

  const updatePowerPolicy = async (next: PowerPolicy) => {
    setPowerPolicy(next);
    setActionError(null);
    try {
      setPowerPolicy(await invoke<PowerPolicy>("set_power_policy", { policy: next }));
    } catch (error) {
      setActionError(errorMessage(error));
    }
  };

  const exportDiagnostics = async () => {
    const path = await saveDialog({
      title: "Export F75 Studio diagnostics",
      defaultPath: `f75-studio-diagnostics-${new Date()
        .toISOString()
        .slice(0, 10)}.json`,
      filters: [{ name: "F75 Studio diagnostics", extensions: ["json"] }],
    });
    if (!path) {
      return;
    }
    setDiagnosticBusy(true);
    setDiagnosticNotice(null);
    setActionError(null);
    try {
      await invoke("export_diagnostics", { path });
      setDiagnosticNotice("Diagnostics exported. Review the JSON before sharing it.");
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setDiagnosticBusy(false);
    }
  };

  const state = stateCopy[snapshot.state];
  const selectedEffect = effectDetails[effect];
  const activeEffect = snapshot.liveEffect
    ? effectDetails[snapshot.liveEffect].name
    : null;
  const connectionGuide = runningInTauri()
    ? connectionGuidance(snapshot)
    : null;
  const lightingSource = snapshot.liveControl
    ? "Live from app"
    : snapshot.queuedLighting
      ? "Queued"
      : snapshot.onboardEffect?.label ?? "Onboard (not read yet)";
  const selectedFnMapping = fnLayer?.mappings.find(
    (mapping) => mapping.ledIndex === selectedFnKey,
  );
  const selectedFnGeometry = F75_GEOMETRY.find(
    (key) => key.ledIndex === selectedFnKey,
  );
  const fnOptionGroups = [...new Set(fnActionOptions.map((option) => option.group))];

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand-mark" aria-label="F75 Studio">
          <span>F</span>
          <strong>75</strong>
        </div>

        <div className="side-rail">
          <button className="rail-button active" aria-label="Lighting studio" title="Lighting studio">
            <SunMedium size={19} />
          </button>
          <button
            className={`rail-button ${keysOpen ? "active" : ""}`}
            onClick={openFnEditor}
            aria-label="Fn key mapping"
            aria-expanded={keysOpen}
            title="Fn key mapping"
          >
            <Keyboard size={19} />
          </button>
          <button
            className={`rail-button ${profilesOpen ? "active" : ""}`}
            onClick={() => setProfilesOpen((open) => !open)}
            aria-label="Lighting profiles"
            aria-expanded={profilesOpen}
            title="Lighting profiles"
          >
            <Layers3 size={19} />
          </button>
        </div>

        <div className={`rail-status ${snapshot.state}`} title={state.label}>
          <span />
        </div>
      </aside>

      <main>
        <header className="topbar">
          <div>
            <p className="eyebrow">F75 Studio / Lighting</p>
            <h1>Make the board yours.</h1>
          </div>

          <div className="device-pill">
            <span className={`status-dot ${snapshot.state}`} />
            <div>
              <strong>{snapshot.deviceName ?? "AULA F75"}</strong>
              <small>
                {snapshot.liveControl && activeEffect
                  ? `${activeEffect} live`
                  : state.label}
              </small>
            </div>
            <button
              className="icon-button"
              onClick={() => void refreshDevice()}
              disabled={busy !== null}
              aria-label="Refresh device"
              title="Refresh device"
            >
              <RefreshCw size={16} className={busy === "refresh" ? "spin" : ""} />
            </button>
          </div>
        </header>

        <section className="workspace">
          <div className="keyboard-stage panel">
            <div className="stage-heading">
              <div>
                <span className="section-kicker">Live preview</span>
                <h2>{selectedEffect.name}</h2>
              </div>
              <div className="stage-meta">
                <span><Radio size={13} /> 2.4 GHz</span>
                <span>
                  {effect === "perKey"
                    ? `${perKeyGroupCount} colors / ${perKeyReportCount} reports`
                    : "81 controls"}
                </span>
              </div>
            </div>

            <div className="canvas-wrap">
              <div
                className="ambient-glow"
                style={{
                  background: `radial-gradient(circle, ${color}42 0%, transparent 68%)`,
                }}
              />
              <KeyboardCanvas
                color={color}
                brightness={brightness}
                live={snapshot.liveControl}
                effect={effect}
                speed={speed}
                perKeyColors={perKeyColors}
                onPaintKey={
                  effect === "perKey"
                    ? (ledIndex) => paintKeys([ledIndex])
                    : undefined
                }
              />
            </div>

            <div className="live-strip">
              <div className="live-copy">
                <span className={`live-icon ${snapshot.liveControl ? "on" : ""}`}>
                  {snapshot.liveControl ? <Zap size={14} /> : <Info size={14} />}
                </span>
                <div>
                  <strong>
                    {snapshot.liveControl && activeEffect
                      ? `${activeEffect} is live`
                      : snapshot.message}
                  </strong>
                  <small>
                    {snapshot.liveControl
                      ? `Streaming uses more battery${
                          snapshot.idleStopSeconds !== null
                            ? ` · auto-stop in ${Math.max(
                                1,
                                Math.ceil(snapshot.idleStopSeconds / 60),
                              )} min`
                            : ""
                        }.${
                          snapshot.linkBudget
                            ? ` ${snapshot.linkBudget.estimatedReportsPerSecond.toFixed(0)} reports/s provisional ceiling.`
                            : ""
                        }`
                      : snapshot.queuedLighting
                        ? "One change is queued. Wake the keyboard to send it."
                      : "Live changes are temporary and never flash firmware."}
                  </small>
                </div>
              </div>
              {snapshot.liveControl && (
                <button
                  className="text-button"
                  onClick={() => void stopLiveControl()}
                  disabled={busy !== null}
                >
                  <CircleStop size={15} />
                  {busy === "stop" ? "Stopping…" : "Stop live control"}
                </button>
              )}
            </div>
          </div>

          <aside className="control-stack">
            <section className="panel control-panel">
              <div className="section-heading">
                <div className="heading-icon"><Palette size={17} /></div>
                <div>
                  <h3>{selectedEffect.name}</h3>
                  <p>{selectedEffect.description}</p>
                </div>
              </div>

              <div className="swatches" role="list" aria-label="Colour presets">
                {presets.map((preset) => (
                  <button
                    key={preset.color}
                    className={`swatch ${color === preset.color ? "selected" : ""}`}
                    style={{ "--swatch": preset.color } as React.CSSProperties}
                    onClick={() => setColor(preset.color)}
                    aria-label={preset.name}
                    title={preset.name}
                  >
                    {color === preset.color && <Check size={14} />}
                  </button>
                ))}
                <label className="custom-color" title="Custom colour">
                  <WandSparkles size={15} />
                  <input
                    type="color"
                    value={color}
                    onChange={(event) => setColor(event.target.value.toUpperCase())}
                    aria-label="Custom colour"
                  />
                </label>
              </div>

              <div className="color-readout">
                <span className="color-chip" style={{ backgroundColor: color }} />
                <div>
                  <small>Selected</small>
                  <strong>{color.toUpperCase()}</strong>
                </div>
                <span className="rgb-copy">
                  {outputColor.red}, {outputColor.green}, {outputColor.blue}
                </span>
              </div>

              {effect === "perKey" && (
                <div className="paint-tools">
                  <div className="paint-tools-heading">
                    <span>Paint zones</span>
                    <small>{perKeyGroupCount}/12 colors</small>
                  </div>
                  <div className="zone-buttons">
                    {keyZones.map((zone) => (
                      <button
                        type="button"
                        key={zone.label}
                        onClick={() => paintKeys(zone.indices)}
                      >
                        {zone.label}
                      </button>
                    ))}
                  </div>
                  <div className="paint-actions">
                    <button
                      type="button"
                      onClick={() =>
                        paintKeys(
                          F75_GEOMETRY.map((key) => key.ledIndex),
                        )
                      }
                    >
                      <Paintbrush size={13} />
                      Fill all
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setPerKeyColors(fullBoard("#000000"))
                      }
                    >
                      <Eraser size={13} />
                      Clear
                    </button>
                  </div>
                  <p>
                    Click or drag across the keyboard. Use arrow keys and Space
                    when the canvas is focused.
                  </p>
                </div>
              )}

              <div className="slider-heading">
                <label htmlFor="brightness">Brightness</label>
                <output>{brightness}%</output>
              </div>
              <div className="slider-row">
                <SunMedium size={14} />
                <input
                  id="brightness"
                  type="range"
                  min="5"
                  max="100"
                  value={brightness}
                  onChange={(event) => setBrightness(Number(event.target.value))}
                  style={{ "--range": `${brightness}%` } as React.CSSProperties}
                />
                <SunMedium size={19} />
              </div>

              {(effect === "breathe" || effect === "wave") && (
                <div className="speed-control">
                  <div className="slider-heading">
                    <label htmlFor="effect-speed">Speed</label>
                    <output>{speed.toFixed(1)}×</output>
                  </div>
                  <div className="slider-row speed-row">
                    <span>Slow</span>
                    <input
                      id="effect-speed"
                      type="range"
                      min="0.5"
                      max="2"
                      step="0.1"
                      value={speed}
                      onChange={(event) => setSpeed(Number(event.target.value))}
                      style={{
                        "--range": `${(speed - 0.5) / 1.5 * 100}%`,
                      } as React.CSSProperties}
                    />
                    <span>Fast</span>
                  </div>
                </div>
              )}

              <button
                className="primary-button"
                onClick={() => void applyEffect()}
                disabled={busy !== null || !runningInTauri()}
              >
                <Sparkles size={17} />
                {busy === "apply"
                  ? "Connecting…"
                  : snapshot.liveControl
                    ? `Update ${selectedEffect.name}`
                    : `Apply ${selectedEffect.name}`}
              </button>
              <button
                className="secondary-button"
                onClick={() => {
                  setProfilesOpen(true);
                  if (activeProfileId === null) {
                    setProfileName(`${selectedEffect.name} profile`);
                  }
                }}
                disabled={!runningInTauri()}
              >
                <Save size={15} />
                {activeProfileId ? "Save or manage profile" : "Save as profile"}
              </button>

              {actionError && (
                <p className="action-error" role="alert">
                  {actionError}
                </p>
              )}
            </section>

            <section className="panel onboard-card">
              <div className="section-heading compact">
                <div className="heading-icon"><Radio size={16} /></div>
                <div>
                  <h3>Onboard presets</h3>
                  <p>Saved to the keyboard and usable without the app</p>
                </div>
                <span className="verified-chip">Readback verified</span>
              </div>
              <div className="onboard-options">
                {onboardEffects.map((option) => {
                  const selected =
                    !snapshot.liveControl &&
                    snapshot.onboardEffect?.code === option.code;
                  const optionBusy = busy === `onboard-${option.code}`;
                  return (
                    <button
                      key={option.code}
                      type="button"
                      className={`onboard-option ${selected ? "active" : ""}`}
                      onClick={() => void applyOnboardEffect(option.code)}
                      disabled={busy !== null || !runningInTauri()}
                      aria-pressed={selected}
                    >
                      <span className="onboard-code">
                        0x{option.code.toString(16).padStart(2, "0").toUpperCase()}
                      </span>
                      <span className="onboard-copy">
                        <strong>{option.name}</strong>
                        <small>{option.description}</small>
                      </span>
                      {optionBusy ? (
                        <RefreshCw size={15} className="spin" />
                      ) : selected ? (
                        <Check size={15} />
                      ) : (
                        <ArrowUp size={15} />
                      )}
                    </button>
                  );
                })}
              </div>
              <p className="onboard-note">
                Only three reversibly tested firmware codes are shown. Unnamed
                presets stay technical until their visuals are confirmed.
              </p>
            </section>

            <section className="panel device-card">
              <div className="section-heading compact">
                <div className="heading-icon"><SlidersHorizontal size={16} /></div>
                <div>
                  <h3>Device</h3>
                  <p>{state.short}</p>
                </div>
                <span className={`status-badge ${snapshot.state}`}>{state.label}</span>
              </div>
              <dl>
                <div>
                  <dt>Transport</dt>
                  <dd>{snapshot.transport ?? "—"}</dd>
                </div>
                <div>
                  <dt>Model</dt>
                  <dd>{snapshot.modelId ?? "Waiting"}</dd>
                </div>
                <div>
                  <dt>Profile rev.</dt>
                  <dd>{snapshot.profileRevision ?? "—"}</dd>
                </div>
                <div>
                  <dt>Lighting source</dt>
                  <dd>{lightingSource}</dd>
                </div>
              </dl>
              {connectionGuide && (
                <div className="connection-guide">
                  <div>
                    <Info size={14} />
                    <strong>{connectionGuide.title}</strong>
                  </div>
                  <ol>
                    {connectionGuide.steps.map((step) => (
                      <li key={step}>{step}</li>
                    ))}
                  </ol>
                  <button
                    type="button"
                    onClick={() => void refreshDevice()}
                    disabled={busy !== null}
                  >
                    <RefreshCw
                      size={13}
                      className={busy === "refresh" ? "spin" : ""}
                    />
                    Check again
                  </button>
                </div>
              )}
              <div className="power-policy">
                <label>
                  <span>
                    <strong>Battery guard</strong>
                    <small>Stop live streaming after no changes</small>
                  </span>
                  <input
                    type="checkbox"
                    checked={powerPolicy.autoStopEnabled}
                    onChange={(event) =>
                      void updatePowerPolicy({
                        ...powerPolicy,
                        autoStopEnabled: event.target.checked,
                      })
                    }
                    disabled={!runningInTauri()}
                  />
                </label>
                <div className={powerPolicy.autoStopEnabled ? "" : "disabled"}>
                  <input
                    type="range"
                    min="1"
                    max="120"
                    step="1"
                    aria-label="Battery guard idle time"
                    value={powerPolicy.idleStopMinutes}
                    onChange={(event) =>
                      setPowerPolicy({
                        ...powerPolicy,
                        idleStopMinutes: Number(event.target.value),
                      })
                    }
                    onPointerUp={() => void updatePowerPolicy(powerPolicy)}
                    onKeyUp={() => void updatePowerPolicy(powerPolicy)}
                    style={{
                      "--range": `${(powerPolicy.idleStopMinutes / 120) * 100}%`,
                    } as React.CSSProperties}
                    disabled={!powerPolicy.autoStopEnabled || !runningInTauri()}
                  />
                  <output>{powerPolicy.idleStopMinutes} min</output>
                </div>
              </div>
              <button
                type="button"
                className="diagnostic-button"
                onClick={() => void exportDiagnostics()}
                disabled={diagnosticBusy || !runningInTauri()}
              >
                <Download size={14} />
                {diagnosticBusy ? "Exporting…" : "Export diagnostics"}
              </button>
              {diagnosticNotice && (
                <p className="diagnostic-notice" role="status" aria-live="polite">
                  {diagnosticNotice}
                </p>
              )}
            </section>
          </aside>
        </section>

        <section className="effect-row">
          <div className="effect-heading">
            <span className="section-kicker">Effect engine</span>
            <h2>Four modes. All real.</h2>
            <p>Choose an effect here, tune it above, then send it to the keyboard.</p>
          </div>
          {(["solid", "breathe", "wave", "perKey"] as const).map((effectId) => {
            const details = effectDetails[effectId];
            return (
              <button
                type="button"
                key={effectId}
                className={`effect-card ${effect === effectId ? "active" : ""}`}
                onClick={() => setEffect(effectId)}
                aria-pressed={effect === effectId}
              >
                <div
                  className={`effect-art ${effectId}-art`}
                  style={{ "--effect": color } as React.CSSProperties}
                />
                <div>
                  <span>{details.cardCopy}</span>
                  <h3>{details.name}</h3>
                </div>
                {effect === effectId && <Check size={17} />}
              </button>
            );
          })}
        </section>
      </main>
      {profilesOpen && (
        <>
          <div
            className="drawer-scrim"
            onClick={() => setProfilesOpen(false)}
            aria-hidden="true"
          />
          <aside
            ref={profileDialogRef}
            className="profile-drawer"
            role="dialog"
            aria-modal="true"
            aria-labelledby="profiles-title"
            tabIndex={-1}
          >
            <div className="drawer-header">
              <div>
                <span className="section-kicker">Local library</span>
                <h2 id="profiles-title">Lighting profiles</h2>
                <p>Private, offline, and stored on this computer.</p>
              </div>
              <button
                className="icon-button"
                onClick={() => setProfilesOpen(false)}
                aria-label="Close profiles"
              >
                <X size={17} />
              </button>
            </div>

            <section className="profile-editor">
              <div className="profile-editor-heading">
                <div>
                  <span>{activeProfileId ? "Selected profile" : "New profile"}</span>
                  {profileIsDirty && <small>Unsaved changes</small>}
                </div>
                <button type="button" onClick={startNewProfile}>
                  <FilePlus2 size={13} />
                  New
                </button>
              </div>
              <label htmlFor="profile-name">Profile name</label>
              <input
                id="profile-name"
                value={profileName}
                maxLength={60}
                onChange={(event) => setProfileName(event.target.value)}
                placeholder="Evening glow"
              />
              <div className="profile-scene-summary">
                <span className="color-chip" style={{ background: color }} />
                <div>
                  <strong>{selectedEffect.name}</strong>
                  <small>
                    {brightness}% brightness
                    {effect === "perKey" ? ` · ${perKeyGroupCount} colors` : ""}
                    {powerPolicy.autoStopEnabled
                      ? ` · battery guard ${powerPolicy.idleStopMinutes} min`
                      : " · battery guard off"}
                  </small>
                </div>
              </div>
              <button
                className="primary-button compact-button"
                onClick={() => void saveCurrentProfile()}
                disabled={profileBusy !== null || !runningInTauri()}
              >
                <Save size={15} />
                {profileBusy === "save"
                  ? "Saving…"
                  : activeProfileId
                    ? "Save changes"
                    : "Create profile"}
              </button>
            </section>

            <div className="library-toolbar">
              <div>
                <strong>Saved profiles</strong>
                <span>{profiles.length}/50</span>
              </div>
              <button
                type="button"
                onClick={() => void importProfile()}
                disabled={profileBusy !== null || !runningInTauri()}
              >
                <Upload size={13} />
                Import JSON
              </button>
            </div>

            <div className="profile-list">
              {profiles.length === 0 ? (
                <div className="empty-library">
                  <Layers3 size={22} />
                  <strong>No saved profiles yet</strong>
                  <p>Your first profile will appear here and survive app restarts.</p>
                </div>
              ) : (
                profiles.map((profile, index) => (
                  <article
                    key={profile.id}
                    className={`profile-card ${
                      profile.id === activeProfileId ? "selected" : ""
                    }`}
                  >
                    <button
                      className="profile-load"
                      type="button"
                      onClick={() => loadProfile(profile)}
                    >
                      <span
                        className="profile-color"
                        style={{
                          background: profilePreview(profile.scene),
                        }}
                      />
                      <span>
                        <strong>{profile.name}</strong>
                        <small>
                          {effectDetails[profile.scene.effect].name} ·{" "}
                          {new Intl.DateTimeFormat(undefined, {
                            month: "short",
                            day: "numeric",
                          }).format(new Date(profile.updatedAt))}
                        </small>
                      </span>
                      {profile.id === activeProfileId && <Check size={15} />}
                    </button>
                    <div className="profile-actions">
                      <button
                        type="button"
                        onClick={() => void moveProfile(index, -1)}
                        disabled={index === 0 || profileBusy !== null}
                        aria-label={`Move ${profile.name} up`}
                        title="Move up"
                      >
                        <ArrowUp size={13} />
                      </button>
                      <button
                        type="button"
                        onClick={() => void moveProfile(index, 1)}
                        disabled={index === profiles.length - 1 || profileBusy !== null}
                        aria-label={`Move ${profile.name} down`}
                        title="Move down"
                      >
                        <ArrowDown size={13} />
                      </button>
                      <button
                        type="button"
                        onClick={() => void duplicateProfile(profile)}
                        disabled={profileBusy !== null}
                        aria-label={`Duplicate ${profile.name}`}
                        title="Duplicate"
                      >
                        <Copy size={13} />
                      </button>
                      <button
                        type="button"
                        onClick={() => void exportProfile(profile)}
                        disabled={profileBusy !== null}
                        aria-label={`Export ${profile.name}`}
                        title="Export JSON"
                      >
                        <Download size={13} />
                      </button>
                      <button
                        type="button"
                        onClick={() => void deleteProfile(profile)}
                        disabled={profileBusy !== null}
                        aria-label={`Delete ${profile.name}`}
                        title="Delete"
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  </article>
                ))
              )}
            </div>

            {(profileNotice || actionError) && (
              <div
                className={`drawer-notice ${actionError ? "error" : ""}`}
                role={actionError ? "alert" : "status"}
                aria-live={actionError ? "assertive" : "polite"}
              >
                {actionError ?? profileNotice}
              </div>
            )}
          </aside>
        </>
      )}
      {keysOpen && (
        <>
          <div
            className="drawer-scrim"
            onClick={() => setKeysOpen(false)}
            aria-hidden="true"
          />
          <aside
            className="profile-drawer key-drawer"
            role="dialog"
            aria-modal="true"
            aria-labelledby="keys-title"
          >
            <div className="drawer-header">
              <div>
                <span className="section-kicker">Verified Fn layer</span>
                <h2 id="keys-title">Key mapping</h2>
                <p>Live device state with exact write and restore checks.</p>
              </div>
              <button
                className="icon-button"
                onClick={() => setKeysOpen(false)}
                aria-label="Close key mapping"
              >
                <X size={17} />
              </button>
            </div>

            <section className="mapping-safety">
              <div>
                <span className="verified-chip">Operator verified</span>
                <strong>Fn-layer standard actions</strong>
              </div>
              <p>
                The first edit saves all 504 bytes locally. Fn, knob, gaps, and
                firmware-specific actions cannot be overwritten here.
              </p>
            </section>

            <div className="mapping-toolbar">
              <div>
                <strong>Physical keys</strong>
                <span>{fnLayer ? `${fnLayer.mappings.length} read` : "Not loaded"}</span>
              </div>
              <button
                type="button"
                onClick={() => void loadFnLayer()}
                disabled={fnBusy !== null}
              >
                <RefreshCw size={13} className={fnBusy === "load" ? "spin" : ""} />
                Read again
              </button>
            </div>

            <div className="mapping-key-grid" aria-label="Fn-layer keys">
              {F75_GEOMETRY.filter((key) => key.kind === "key").map((key) => {
                const mapping = fnLayer?.mappings.find(
                  (candidate) => candidate.ledIndex === key.ledIndex,
                );
                return (
                  <button
                    key={key.id}
                    type="button"
                    className={`${selectedFnKey === key.ledIndex ? "selected" : ""} ${
                      mapping && !mapping.editable ? "locked" : ""
                    }`}
                    onClick={() => selectFnKey(key.ledIndex)}
                    title={
                      mapping
                        ? `${key.label}: ${fnActionLabel(mapping.action)}`
                        : key.label
                    }
                  >
                    {key.label}
                  </button>
                );
              })}
            </div>

            <section className="mapping-editor">
              <div className="mapping-selected">
                <span>Fn +</span>
                <strong>{selectedFnGeometry?.label ?? `Slot ${selectedFnKey}`}</strong>
                <small>
                  {selectedFnMapping
                    ? fnActionLabel(selectedFnMapping.action)
                    : "Read the layer to inspect this key"}
                </small>
              </div>

              {selectedFnMapping?.editable ? (
                <>
                  <label htmlFor="fn-action">New action</label>
                  <select
                    id="fn-action"
                    value={selectedFnAction}
                    onChange={(event) => setSelectedFnAction(event.target.value)}
                    disabled={fnBusy !== null}
                  >
                    {!selectedFnAction && (
                      <option value="">Choose a verified action…</option>
                    )}
                    {fnOptionGroups.map((group) => (
                      <optgroup key={group} label={group}>
                        {fnActionOptions
                          .filter((option) => option.group === group)
                          .map((option) => (
                            <option key={option.id} value={option.id}>
                              {option.label}
                            </option>
                          ))}
                      </optgroup>
                    ))}
                  </select>
                  <button
                    className="primary-button compact-button"
                    onClick={() => void applyFnAction()}
                    disabled={fnBusy !== null || !selectedFnAction}
                  >
                    <Keyboard size={15} />
                    {fnBusy === "apply" ? "Writing and verifying…" : "Save Fn action"}
                  </button>
                </>
              ) : (
                <div className="mapping-locked-copy">
                  <Info size={15} />
                  <p>
                    This entry is protected because it is the Fn key or uses an
                    undecoded firmware action.
                  </p>
                </div>
              )}
            </section>

            <button
              className="restore-layer-button"
              type="button"
              onClick={() => void restoreFnLayer()}
              disabled={fnBusy !== null || !fnLayer?.restoreAvailable}
            >
              <RotateCcw size={14} />
              {fnBusy === "restore" ? "Restoring and verifying…" : "Restore saved Fn layer"}
            </button>

            {(fnNotice || actionError) && (
              <div
                className={`drawer-notice ${actionError ? "error" : ""}`}
                role={actionError ? "alert" : "status"}
              >
                {actionError ?? fnNotice}
              </div>
            )}
          </aside>
        </>
      )}
    </div>
  );
}
