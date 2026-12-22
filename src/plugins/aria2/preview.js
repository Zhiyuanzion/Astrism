// Local browser preview only. Never connects to the native service.
const mockState={
  aria2Tasks: [
    {
      gid: "2089b05ecca3d829",
      status: "active",
      name: "ubuntu-24.04.2-live-server-amd64.iso",
      file_path: "D:/Downloads/ubuntu-24.04.2-live-server-amd64.iso",
      dir: "D:/Downloads",
      total_length: 2780000000,
      completed_length: 1490000000,
      download_speed: 14680064,
      upload_speed: 262144,
      connections: 16,
      progress_pct: 53.6,
      error_message: null,
    },
    {
      gid: "9c1147ab0192fe02",
      status: "waiting",
      name: "rust-1.99.1-x86_64-pc-windows-msvc.tar.gz",
      file_path: "D:/Downloads/rust-1.99.1-x86_64-pc-windows-msvc.tar.gz",
      dir: "D:/Downloads",
      total_length: 412000000,
      completed_length: 0,
      download_speed: 0,
      upload_speed: 0,
      connections: 0,
      progress_pct: 0,
      error_message: null,
    },
    {
      gid: "3f22019cd8a01122",
      status: "complete",
      name: "tauri-webview2-bootstrapper.exe",
      file_path: "D:/Downloads/tauri-webview2-bootstrapper.exe",
      dir: "D:/Downloads",
      total_length: 1840000,
      completed_length: 1840000,
      download_speed: 0,
      upload_speed: 0,
      connections: 0,
      progress_pct: 100,
      error_message: null,
    },
    {
      gid: "err0019cd8a01199",
      status: "error",
      name: "broken-mirror-model.safetensors",
      file_path: "D:/Downloads/broken-mirror-model.safetensors",
      dir: "D:/Downloads",
      total_length: 900000000,
      completed_length: 12000000,
      download_speed: 0,
      upload_speed: 0,
      connections: 0,
      progress_pct: 1.3,
      error_message: "HTTP 403 Forbidden",
    },
  ],
};

export function preview(cmd,args) {
  switch(cmd) {
    case "test":
    case "overview": {
    for (const task of mockState.aria2Tasks) {
      if (task.status === "active") {
        task.completed_length = Math.min(
          task.total_length,
          task.completed_length + task.download_speed * 1.5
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
      const stopped = mockState.aria2Tasks.filter((t) => t.status === "complete" || t.status === "removed" || t.status === "error");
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
      const seg = uri.split("?")[0].split("/").filter(Boolean).pop() || `download-${gid.slice(0, 6)}`;
      const dir = args.dir || "D:/Downloads";
      mockState.aria2Tasks.unshift({
        gid,
        status: "active",
        name: seg,
        file_path: `${dir}/${seg}`,
        dir,
        total_length: 524288000,
        completed_length: 10485760,
        download_speed: 6291456,
        upload_speed: 65536,
        connections: Number(args.split || 8),
        progress_pct: 2.0,
        error_message: null,
      });
      return gid;
    }
    case "options":
      return "OK";
    case "open":
    case "reveal":
      throw new Error("浏览器预览模式无法调用系统打开文件，请在 Tauri 客户端中使用。");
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
    default: throw Error("预览不支持此命令");
  }
}
