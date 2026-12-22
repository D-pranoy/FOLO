import { mount } from "svelte";

import App from "./App.svelte";
import { applyAppearance } from "./lib/appearance";
import "./styles/base.css";

applyAppearance();
mount(App, { target: document.body });
