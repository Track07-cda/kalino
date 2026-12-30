// The window starts in the user's language; #island opens the island instead.
import { mount } from "svelte";
import App from "./App.svelte";
import Island from "./Island.svelte";
import { lang } from "./host";
import "./app.css";

document.documentElement.lang = lang();
mount(location.hash === "#island" ? Island : App, { target: document.body });
