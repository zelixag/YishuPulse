import { getCurrentWindow } from "@tauri-apps/api/window";

import { renderCard } from "./card";
import { renderWallpaper } from "./wallpaper";

const label = getCurrentWindow().label;

if (label === "card") {
  renderCard();
} else if (label === "cleanup") {
  void import("./cleanup").then((module) => module.renderCleanup());
} else if (label === "migrate") {
  void import("./migrate").then((module) => module.renderMigration());
} else {
  renderWallpaper();
}
