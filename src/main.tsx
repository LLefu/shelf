import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { TrayMenu } from "./components/TrayMenu";

// The tray menu is a second, small window of the same app (index.html#tray).
const isTrayMenu = window.location.hash === "#tray";
if (isTrayMenu) document.body.classList.add("tray-window");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {isTrayMenu ? (
      <TrayMenu />
    ) : (
      <ErrorBoundary>
        <App />
      </ErrorBoundary>
    )}
  </React.StrictMode>,
);
