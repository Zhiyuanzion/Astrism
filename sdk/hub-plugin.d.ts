/** Hub Plugin API v2. Built-in and installed JavaScript extensions execute as trusted application code. */
export type MaybePromise<T> = T | Promise<T>;
export type Dispose = () => void;
export type Permission =
  | "view"
  | "settings"
  | "metrics"
  | "search"
  | "commands"
  | "storage"
  | "native"
  | "events"
  | "services"
  | "workspace"
  | "projects"
  | "poll"
  | "copy";
export type Destination = "workspace" | "newChat" | "swarm" | "settings" | "plugins";
export type Field = { key: string; label: string; placeholder?: string; reloadOnChange?: boolean } & (
  | { type: "url" | "text"; default: string }
  | { type: "number"; min: number; max: number; default: number }
  | { type: "password"; presence: string; defaultConfigured?: boolean }
);
export interface Manifest {
  id: string;
  apiVersion: 2;
  version: string;
  name: string;
  description: string;
  author: string;
  category: string;
  icon: "chart" | "download" | "blocks" | "compass" | "note";
  accent?: "blue" | "teal" | "violet";
  permissions: Permission[];
  fields?: Field[];
  /** Only native commands registered to this extension. */
  commands?: string[];
  events?: string[];
  services?: string[];
}
export type Settings = Record<string, string | number | boolean>;
export interface SearchEntry {
  title: string;
  kind: string;
  sub: string;
  run?: () => MaybePromise<void>;
}
export interface Context {
  readonly apiVersion: 2;
  readonly manifest: Readonly<Manifest>;
  readonly root: HTMLElement;
  readonly signal: AbortSignal;
  readonly visible: boolean;
  open(): void;
  refresh(): Promise<void>;
  changed(): void;
  status(level: "online" | "offline" | "error" | "active", message: string): void;
  metric(label: string, value: string, tone?: "" | "warn" | "danger"): void;
  onDispose(callback: Dispose): Dispose;
  listen<T extends Event>(
    target: EventTarget,
    type: string,
    handler: (event: T) => void,
    options?: AddEventListenerOptions,
  ): Dispose;
  interval(callback: () => MaybePromise<void>, ms: number): Dispose;
  search(provider: (lowercaseQuery: string) => SearchEntry[]): void;
  copy(text: string): Promise<void>;
  call<T = unknown>(command: string, params?: Record<string, unknown>): Promise<T>;
  onNative<T = unknown>(event: string, handler: (payload: T) => MaybePromise<void>): Promise<Dispose>;
  readonly commands: {
    register(name: string, title: string, run: () => MaybePromise<unknown>): Dispose;
    execute(name: string): Promise<unknown>;
  };
  readonly settings: {
    get(): Settings;
    update(patch: Settings): Promise<Settings>;
    onChange(fn: (settings: Settings) => MaybePromise<void>): Dispose;
    open(): void;
  };
  readonly storage: {
    get<T>(key: string, fallback: T): T;
    get<T = unknown>(key: string): T | null;
    set(key: string, value: unknown): void;
    remove(key: string): void;
  };
  readonly events: {
    on<T = unknown>(name: string, handler: (payload: T) => MaybePromise<void>): Dispose;
    emit(name: string, data: unknown): void;
  };
  readonly projects: {
    registerProfile(profile: ProjectProfile): Dispose;
  };
  readonly workspace: {
    open(target: Destination, agentType?: string): void;
    focus(): MaybePromise<void>;
  };
  readonly services: {
    provide(name: string, value: unknown): Dispose;
    get<T = unknown>(name: string): T | undefined;
  };
}
export interface Controller {
  refresh?(): MaybePromise<void>;
  /** Milliseconds after the preceding refresh completes. */
  poll?: number | (() => number);
  dispose?(): MaybePromise<void>;
}
export interface Extension {
  activate(ctx: Context): MaybePromise<Controller | void>;
}
export interface LocalPackage {
  id: string;
  apiVersion: 2;
  version: string;
  name: string;
  author?: string;
  description: string;
  icon?: Manifest["icon"];
  notes?: boolean;
  actions: (
    | { type: "open"; label: string; target: Destination }
    | { type: "copy"; label: string; text: string }
  )[];
}
export interface CodePackage {
  id: string;
  apiVersion: 2;
  version: string;
  name: string;
  description: string;
  author?: string;
  category?: string;
  icon?: Manifest["icon"];
  permissions?: Exclude<Permission, "native">[];
  fields?: Field[];
  services?: string[];
  entry?: string;
  code?: string;
  files?: Record<string, string>;
  style?: string;
}
export interface Downloads {
  readonly name: string;
  readonly online: boolean;
  open(): void;
  refresh(): Promise<void>;
  summary(): string;
  add(uri: string, options?: { dir?: string; split?: number }): Promise<string>;
}
export interface ModelGateway {
  readonly name: string;
  readonly online: boolean;
  readonly models: readonly {
    id: string;
    display_name?: string;
    owned_by?: string;
    reasoning_levels?: string[];
  }[];
  open(): void;
  refresh(): Promise<void>;
  loadModels(): Promise<ModelGateway["models"]>;
  summary(): string;
}

/** A project-local runtime extension. The profile assignment persists in the project, even when the package is disabled. */
export interface ProjectContext {
  readonly path: string;
  readonly name: string;
  read<T = unknown>(key: string): Promise<T | null>;
  write(key: string, value: unknown): Promise<void>;
  list(relative?: string): Promise<{entries: {name:string;dir:boolean;size:number}[]}>;
  preview(relative: string): Promise<{kind:string;text?:string;path?:string;truncated?:boolean}>;
  readText(relative: string): Promise<string>;
  openFile(relative: string): Promise<void>;
}
export interface ProjectRun {
  id:string; kind:"run"|"build"|"test"|"debug"; command:string; cwd:string;
  startedAt:string; endedAt?:string; exitCode?:number|null;
  state:"running"|"success"|"failed"|"cancelled"; output?:string;
}
export interface ProjectProfile {
  id:string; name:string; modeColor?:{light:string;dark:string}; hide?: ("worktree"|"ide")[];
  terminalKinds?: ("run"|"debug"|"build"|"test"|"shell")[];
  panes:{id:string;label:string;mount(root:HTMLElement,project:ProjectContext):MaybePromise<{refresh?():MaybePromise<void>;dispose?():void}|void>}[];
  onRun?(project:ProjectContext,event:ProjectRun):MaybePromise<void>;
}
