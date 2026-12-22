import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { reactive } from "vue";
import { i18n } from "../i18n";
import { inTauri, downloadNetworkConfig, settings } from "../reader";

export const GITHUB_REPO_URL = "https://github.com/ssnangua/SuperManGa";
export const GITHUB_RELEASES_LATEST_URL = `${GITHUB_REPO_URL}/releases/latest`;

export type UpdateCheckResult = {
  updateAvailable: boolean;
  currentVersion: string;
  latestVersion: string;
  htmlUrl: string;
  inAppUpdate?: boolean;
  installerUrl?: string | null;
  installerName?: string | null;
  installerBytes?: number | null;
};

export type AppUpdateKind = {
  windows: boolean;
  installed: boolean;
  inAppUpdate: boolean;
};

export type UpdateDownloadProgress = {
  percent: number;
  transferred: number;
  total: number;
};

export type UpdateUiPhase =
  | "idle"
  | "checking"
  | "available"
  | "downloading"
  | "ready"
  | "info";

export const updateUi = reactive({
  phase: "idle" as UpdateUiPhase,
  latestVersion: "",
  htmlUrl: GITHUB_RELEASES_LATEST_URL,
  infoTitle: "",
  infoMessage: "",
  /** Optional technical detail (e.g. HTTP error); shown behind a disclosure. */
  infoDetail: "",
  /** Installed Windows build: download + quit-and-install in app. */
  inAppUpdate: false,
  windowsPortable: false,
  downloadPercent: 0,
  downloadTransferred: 0,
  downloadTotal: 0,
});

let progressUnlisten: UnlistenFn | null = null;

export function dismissUpdateUi() {
  if (updateUi.phase === "checking" || updateUi.phase === "downloading") return;
  updateUi.phase = "idle";
}

export async function openGithubRepo() {
  if (!inTauri()) {
    window.open(GITHUB_REPO_URL, "_blank", "noopener,noreferrer");
    return;
  }
  await openUrl(GITHUB_REPO_URL);
}

export async function openUpdateDownloadPage(url?: string) {
  const target = (url || updateUi.htmlUrl || GITHUB_RELEASES_LATEST_URL).trim();
  if (!target) return;
  if (!inTauri()) {
    window.open(target, "_blank", "noopener,noreferrer");
    return;
  }
  await openUrl(target);
}

async function refreshUpdateKind() {
  if (!inTauri()) {
    updateUi.inAppUpdate = false;
    updateUi.windowsPortable = false;
    return;
  }
  try {
    const kind = await invoke<AppUpdateKind>("app_update_kind");
    updateUi.windowsPortable = kind.windows && !kind.installed;
    if (!kind.inAppUpdate) updateUi.inAppUpdate = false;
  } catch {
    updateUi.windowsPortable = false;
  }
}

function showAvailable(result: UpdateCheckResult) {
  updateUi.latestVersion = result.latestVersion;
  updateUi.htmlUrl = result.htmlUrl || GITHUB_RELEASES_LATEST_URL;
  updateUi.inAppUpdate = !!result.inAppUpdate;
  updateUi.phase = "available";
}

function showInfo(title: string, message: string, detail = "") {
  updateUi.infoTitle = title;
  updateUi.infoMessage = message;
  updateUi.infoDetail = detail.trim();
  updateUi.phase = "info";
}

async function fetchUpdateCheck(): Promise<UpdateCheckResult> {
  return invoke<UpdateCheckResult>("check_app_update", {
    network: downloadNetworkConfig(),
  });
}

/** Pull a readable reason from Tauri invoke / network errors. */
function invokeErrorText(err: unknown): string {
  if (typeof err === "string") return err.trim();
  if (err instanceof Error) return err.message.trim();
  if (err && typeof err === "object") {
    const bag = err as Record<string, unknown>;
    for (const key of ["message", "error", "data"] as const) {
      const value = bag[key];
      if (typeof value === "string" && value.trim()) return value.trim();
    }
  }
  const text = String(err ?? "").trim();
  return text && text !== "[object Object]" ? text : "";
}

async function ensureProgressListen() {
  if (progressUnlisten || !inTauri()) return;
  progressUnlisten = await listen<UpdateDownloadProgress>(
    "app-update-progress",
    (event) => {
      if (updateUi.phase !== "downloading") return;
      const payload = event.payload;
      updateUi.downloadPercent = Math.min(
        100,
        Math.max(0, Math.round(payload.percent || 0)),
      );
      updateUi.downloadTransferred = Math.max(0, payload.transferred || 0);
      updateUi.downloadTotal = Math.max(0, payload.total || 0);
    },
  );
}

export async function startUpdateDownload() {
  if (!updateUi.inAppUpdate) {
    const url = updateUi.htmlUrl;
    dismissUpdateUi();
    await openUpdateDownloadPage(url);
    return;
  }
  updateUi.phase = "downloading";
  updateUi.downloadPercent = 0;
  updateUi.downloadTransferred = 0;
  updateUi.downloadTotal = 0;
  await ensureProgressListen();
  try {
    await invoke<string>("download_app_update", {
      network: downloadNetworkConfig(),
    });
    updateUi.downloadPercent = 100;
    updateUi.phase = "ready";
  } catch (err) {
    showInfo(
      i18n.global.t("updateDownloadFailed"),
      i18n.global.t("updateDownloadFailedHint"),
      invokeErrorText(err),
    );
  }
}

export async function quitAndInstallUpdate() {
  try {
    await invoke("install_app_update");
  } catch (err) {
    showInfo(
      i18n.global.t("updateInstallFailed"),
      i18n.global.t("updateInstallFailedHint"),
      invokeErrorText(err),
    );
  }
}

/** Silent startup check: only opens the download prompt when a newer release exists. */
export async function checkUpdateOnStartup(): Promise<void> {
  if (!inTauri() || !settings.checkUpdateOnStartup) return;
  // Same gate as auto-resume: only the first live reader process probes GitHub.
  const isPrimary = await invoke<boolean>("is_primary_instance");
  if (!isPrimary) return;
  // Defer so first paint / boot IPC are not competing with a GitHub probe.
  await new Promise<void>((resolve) => {
    window.setTimeout(resolve, 1500);
  });
  try {
    await refreshUpdateKind();
    const result = await fetchUpdateCheck();
    if (result.updateAvailable) showAvailable(result);
  } catch {
    // Network / no releases yet — stay quiet on startup.
  }
}

/** Manual check from the Help menu: show checking UI immediately, then the outcome. */
export async function checkForUpdates(): Promise<void> {
  if (updateUi.phase === "checking" || updateUi.phase === "downloading") return;
  if (updateUi.phase === "ready") {
    updateUi.phase = "ready";
    return;
  }
  if (!inTauri()) {
    showInfo(i18n.global.t("checkForUpdates"), i18n.global.t("desktopOnly"));
    return;
  }
  updateUi.phase = "checking";
  try {
    await refreshUpdateKind();
    const result = await fetchUpdateCheck();
    updateUi.inAppUpdate = !!result.inAppUpdate;
    const pending = await invoke<boolean>("pending_app_update").catch(() => false);
    if (pending && updateUi.inAppUpdate) {
      updateUi.latestVersion = result.latestVersion || updateUi.latestVersion;
      updateUi.phase = "ready";
      return;
    }
    if (result.updateAvailable) showAvailable(result);
    else showInfo(i18n.global.t("checkForUpdates"), i18n.global.t("updateUpToDate"));
  } catch (err) {
    showInfo(
      i18n.global.t("updateCheckFailed"),
      i18n.global.t("updateCheckFailedHint"),
      invokeErrorText(err),
    );
  }
}
