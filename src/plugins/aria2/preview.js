// Local browser preview only. Never connects to the native service.
const now = Date.now();
const mockState = {
  aria2Tasks: [
    {
      gid: "2089b05ecca3d829",
      status: "active",
      name: "ubuntu-24.04.2-live-server-amd64.iso",
      uri: "https://releases.ubuntu.com/24.04/ubuntu-24.04.2-live-server-amd64.iso",
      file_path: "D:/Downloads/ubuntu-24.04.2-live-server-amd64.iso",
      dir: "D:/Downloads",
      total_length: 2780000000,
      completed_length: 1490000000,
      download_speed: 14680064,
      upload_speed: 262144,
      connections: 16,
      num_files: 1,
      progress_pct: 53.6,
      error_message: null,
    },
    {
      gid: "9c1147ab0192fe02",
      status: "waiting",
      name: "rust-1.99.1-x86_64-pc-windows-msvc.tar.gz",
      uri: "https://static.rust-lang.org/dist/rust-1.99.1-x86_64-pc-windows-msvc.tar.gz",
      file_path: "D:/Downloads/rust-1.99.1-x86_64-pc-windows-msvc.tar.gz",
      dir: "D:/Downloads",
      total_length: 412000000,
      completed_length: 0,
      download_speed: 0,
      upload_speed: 0,
      connections: 0,
      num_files: 1,
      progress_pct: 0,
      error_message: null,
    },
    {
      gid: "3f22019cd8a01122",
      status: "complete",
      name: "tauri-webview2-bootstrapper.exe",
      uri: "https://go.microsoft.com/fwlink/p/?LinkId=2124703",
      file_path: "D:/Downloads/tauri-webview2-bootstrapper.exe",
      dir: "D:/Downloads",
      total_length: 1840000,
      completed_length: 1840000,
      download_speed: 0,
      upload_speed: 0,
      connections: 0,
      num_files: 1,
      progress_pct: 100,
      error_message: null,
    },
    {
      gid: "err0019cd8a01199",
      status: "error",
      name: "broken-mirror-model.safetensors",
      uri: "https://mirror.example.org/models/broken-mirror-model.safetensors",
      file_path: "D:/Downloads/broken-mirror-model.safetensors",
      dir: "D:/Downloads",
      total_length: 900000000,
      completed_length: 12000000,
      download_speed: 0,
      upload_speed: 0,
      connections: 0,
      num_files: 1,
      progress_pct: 1.3,
      error_message: "HTTP 403 Forbidden",
    },
  ],
  history: [
    {
      gid: "3f22019cd8a01122",
      name: "tauri-webview2-bootstrapper.exe",
      uri: "https://go.microsoft.com/fwlink/p/?LinkId=2124703",
      dir: "D:/Downloads",
      file_path: "D:/Downloads/tauri-webview2-bootstrapper.exe",
      total_length: 1840000,
      completed_length: 1840000,
      status: "complete",
      error_message: null,
      recorded_at: now - 18 * 60 * 1000,
      file_exists: true,
    },
    {
      gid: "err0019cd8a01199",
      name: "broken-mirror-model.safetensors",
      uri: "https://mirror.example.org/models/broken-mirror-model.safetensors",
      dir: "D:/Downloads",
      file_path: "D:/Downloads/broken-mirror-model.safetensors",
      total_length: 900000000,
      completed_length: 12000000,
      status: "error",
      error_message: "HTTP 403 Forbidden",
      recorded_at: now - 45 * 60 * 1000,
      file_exists: false,
    },
    {
      gid: "hist9910ab3456cd",
      name: "ffmpeg-7.1-essentials_build.7z",
      uri: "https://www.gyan.dev/ffmpeg/builds/ffmpeg-7.1-essentials_build.7z",
      dir: "D:/Tools",
      file_path: "D:/Tools/ffmpeg-7.1-essentials_build.7z",
      total_length: 31457280,
      completed_length: 31457280,
      status: "complete",
      error_message: null,
      recorded_at: now - 26 * 3600 * 1000,
      file_exists: true,
    },
  ],
};

function syncMockHistory(stoppedTasks) {
  for (const t of stoppedTasks) {
    const existing = mockState.history.find((h) => h.gid === t.gid);
    if (existing) {
      existing.status = t.status;
      existing.name = t.name;
      existing.uri = t.uri || existing.uri;
      existing.dir = t.dir || existing.dir;
      existing.file_path = t.file_path || existing.file_path;
      existing.total_length = t.total_length || existing.total_length;
      existing.completed_length = t.completed_length;
      existing.error_message = t.error_message;
    } else {
      mockState.history.unshift({
        gid: t.gid,
        name: t.name,
        uri: t.uri || null,
        dir: t.dir || null,
        file_path: t.file_path || null,
        total_length: t.total_length,
        completed_length: t.completed_length,
        status: t.status,
        error_message: t.error_message,
        recorded_at: Date.now(),
        file_exists: t.status === "complete",
      });
    }
  }
}

export function preview(cmd, args = {}) {
  switch (cmd) {
    case "test":
    case "overview": {
      for (const task of mockState.aria2Tasks) {
        if (task.status === "active") {
          task.completed_length = Math.min(
            task.total_length,
            task.completed_length + task.download_speed * 1.5,
          );
          task.progress_pct =
            task.total_length > 0 ? (task.completed_length / task.total_length) * 100 : 0;
          if (task.completed_length >= task.total_length) {
            task.status = "complete";
            task.download_speed = 0;
          }
        }
      }

      const active = mockState.aria2Tasks.filter((t) => t.status === "active");
      const waiting = mockState.aria2Tasks.filter((t) => t.status === "waiting" || t.status === "paused");
      const stopped = mockState.aria2Tasks.filter(
        (t) => t.status === "complete" || t.status === "removed" || t.status === "error",
      );
      syncMockHistory(stopped);
      const dl = active.reduce((acc, t) => acc + t.download_speed, 0);
      const ul = active.reduce((acc, t) => acc + t.upload_speed, 0);
      return {
        stat: {
          download_speed: dl,
          upload_speed: ul,
          num_active: active.length,
          num_waiting: waiting.length,
          num_stopped: stopped.length,
        },
        active,
        waiting,
        stopped,
      };
    }
    case "addUri": {
      const uri = String(args.uri || "").trim();
      if (!uri) throw new Error("下载链接不能为空");
      const gid = Math.random().toString(16).slice(2, 18);
      const inferred = uri.split("?")[0].split("/").filter(Boolean).pop() || `download-${gid.slice(0, 6)}`;
      const seg = String(args.out || "").trim() || inferred;
      const dir = String(args.dir || "").trim() || "D:/Downloads";
      const paused = Boolean(args.pause);
      mockState.aria2Tasks.unshift({
        gid,
        status: paused ? "paused" : "active",
        name: seg,
        uri,
        file_path: `${dir}/${seg}`,
        dir,
        total_length: 524288000,
        completed_length: paused ? 0 : 10485760,
        download_speed: paused ? 0 : 6291456,
        upload_speed: paused ? 0 : 65536,
        connections: paused ? 0 : Number(args.split || 8),
        num_files: 1,
        progress_pct: paused ? 0 : 2.0,
        error_message: null,
      });
      return gid;
    }
    case "options":
      return "OK";
    case "open":
    case "reveal":
      throw new Error("浏览器预览模式无法调用系统打开文件，请在 Tauri 客户端中使用。");
    case "pickDir":
      return args.initial_dir || "D:/Downloads";
    case "history":
      return [...mockState.history].sort((a, b) => (b.recorded_at || 0) - (a.recorded_at || 0));
    case "deleteHistory": {
      const idx = mockState.history.findIndex((h) => h.gid === args.gid);
      if (idx !== -1) {
        mockState.history.splice(idx, 1);
        return true;
      }
      return false;
    }
    case "clearHistory": {
      const before = mockState.history.length;
      if (args.status === "failed") {
        mockState.history = mockState.history.filter((h) => h.status === "complete");
      } else if (args.status) {
        mockState.history = mockState.history.filter((h) => h.status !== args.status);
      } else {
        mockState.history = [];
      }
      return before - mockState.history.length;
    }
    case "unpauseAll": {
      for (const t of mockState.aria2Tasks) {
        if (t.status === "paused" || t.status === "waiting") {
          t.status = "active";
          t.download_speed = 8388608;
        }
      }
      return "OK";
    }
    case "purgeDownloadResult": {
      mockState.aria2Tasks = mockState.aria2Tasks.filter(
        (t) => t.status !== "complete" && t.status !== "error" && t.status !== "removed",
      );
      return "OK";
    }
    case "pauseAll":
    case "control": {
      const { action, gid } = args;
      const idx = mockState.aria2Tasks.findIndex((t) => t.gid === gid);
      if (cmd === "pauseAll" || action === "pauseAll") {
        for (const t of mockState.aria2Tasks) {
          if (t.status === "active") {
            t.status = "paused";
            t.download_speed = 0;
          }
        }
        return "OK";
      }
      if (idx === -1) return "OK";
      const task = mockState.aria2Tasks[idx];
      if (action === "pause") {
        task.status = "paused";
        task.download_speed = 0;
      } else if (action === "unpause") {
        task.status = "active";
        task.download_speed = 8388608;
      } else if (action === "remove" || action === "removeDownloadResult") {
        mockState.aria2Tasks.splice(idx, 1);
      }
      return gid;
    }
    default:
      throw Error("预览不支持此命令");
  }
}
