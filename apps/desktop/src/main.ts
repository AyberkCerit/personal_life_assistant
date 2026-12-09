import { mount } from "svelte";
import App from "./App.svelte";
import { shellFor } from "./lib/platform";
import "./theme/tokens.css";
import "./app.css";

// The desktop keeps its three-pane window and starts as before; a phone gets its own shell, loaded
// as a separate chunk the desktop never fetches (mobile spec § 11.3, İK-14).
const shell = shellFor(import.meta.env.TAURI_ENV_PLATFORM, location.search);
document.documentElement.dataset.shell = shell;
const target = document.getElementById("app")!;
if (shell === "mobile") void import("./MobileApp.svelte").then(({ default: MobileApp }) => mount(MobileApp, { target }));
else mount(App, { target });
