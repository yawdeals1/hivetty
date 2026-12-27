import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";
import { api } from "./lib/api";

// Release builds have no console: put errors in the log file. A repeating error can't flood it.
let errorsLeft = 50;
const report = (what: string, e: unknown) => {
  if (errorsLeft-- <= 0) return;
  void api.uiError(`${what}: ${e instanceof Error ? (e.stack ?? e.message) : String(e)}`).catch(() => {});
};
window.addEventListener("error", (e) => report("error", e.error ?? e.message));
window.addEventListener("unhandledrejection", (e) => report("unhandled rejection", e.reason));

createRoot(document.getElementById("root")!).render(<App />);
