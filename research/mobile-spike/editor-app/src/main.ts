import "../../../../apps/desktop/src/theme/tokens.css";
import "../../../../apps/desktop/src/app.css";
import { mount } from "svelte";
import App from "./App.svelte";

mount(App, { target: document.getElementById("app")! });
