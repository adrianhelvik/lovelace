import { render } from "solid-js/web";
import { isTauri } from "@tauri-apps/api/core";
import App from "./App";
import { logUncaughtPageErrors } from "./pageErrors";
import "./styles.css";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");
if (isTauri()) logUncaughtPageErrors();
render(() => <App />, root);
