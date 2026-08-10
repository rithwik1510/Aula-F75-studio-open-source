export type ConnectionState =
  | "connected"
  | "asleep"
  | "offChannel"
  | "disconnected"
  | "unavailable";

export type LightingEffect = "solid" | "breathe" | "wave" | "perKey";

export type ProfileKeyColor = {
  ledIndex: number;
  color: string;
};

export type ProfileScene =
  | {
      effect: "solid";
      color: string;
      brightness: number;
    }
  | {
      effect: "breathe" | "wave";
      color: string;
      brightness: number;
      speed: number;
    }
  | {
      effect: "perKey";
      brightness: number;
      keys: ProfileKeyColor[];
    };

export type LightingProfile = {
  schemaVersion: number;
  id: string;
  name: string;
  createdAt: string;
  updatedAt: string;
  scene: ProfileScene;
  powerPolicy: PowerPolicy | null;
};

export type ProfileDraft = {
  id: string | null;
  name: string;
  scene: ProfileScene;
  powerPolicy: PowerPolicy | null;
};

export type DeviceSnapshot = {
  state: ConnectionState;
  deviceName: string | null;
  transport: string | null;
  modelId: string | null;
  profileRevision: number | null;
  liveControl: boolean;
  liveEffect: LightingEffect | null;
  liveColor: string | null;
  onboardEffect: {
    code: number;
    label: string;
    nameVerified: boolean;
  } | null;
  queuedLighting: boolean;
  idleStopSeconds: number | null;
  linkBudget: {
    reportsPerFrame: number;
    frameIntervalMs: number;
    maxFramesPerSecond: number;
    estimatedReportsPerSecond: number;
    measured: boolean;
  } | null;
  message: string;
};

export type PowerPolicy = {
  autoStopEnabled: boolean;
  idleStopMinutes: number;
};

export type FnAction =
  | { kind: "disabled" }
  | { kind: "keyboard"; modifiers: number; usage: number }
  | { kind: "consumer"; usage: number }
  | { kind: "opaque"; family: number; data: number[] };

export type FnMapping = {
  ledIndex: number;
  action: FnAction;
  editable: boolean;
};

export type FnLayerSnapshot = {
  mappings: FnMapping[];
  restoreAvailable: boolean;
  message: string;
};
