import { mount } from "svelte";

import Gallery from "./Gallery.svelte";
import { applyAppearance } from "./lib/appearance";
import "./styles/base.css";

applyAppearance();
mount(Gallery, { target: document.body });
