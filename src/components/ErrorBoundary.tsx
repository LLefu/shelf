import { Component, type ReactNode } from "react";
import { WindowControls } from "./WindowControls";

interface State {
  error: Error | null;
}

/** Shows what went wrong (with a way out) instead of a blank window when rendering crashes. */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error) {
    console.error("Shelf crashed while rendering:", error);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      // The window has no Windows title bar: this screen must still drag, minimize and close.
      <div className="crash" data-tauri-drag-region>
        <WindowControls />
        <h2>Something went wrong</h2>
        <p className="muted">Shelf hit an unexpected error. Your library is safe. Reloading usually fixes this.</p>
        <pre>{this.state.error.message}</pre>
        <div className="row">
          <button className="btn" onClick={() => this.setState({ error: null })}>
            Try again
          </button>
          <button className="btn primary" onClick={() => window.location.reload()}>
            Reload Shelf
          </button>
        </div>
      </div>
    );
  }
}
