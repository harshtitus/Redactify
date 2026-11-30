/** Frontend entry point. */

import React from "react";
import ReactDOM from "react-dom/client";

import { App } from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary/ErrorBoundary";
import "./styles/app.css";

const container = document.getElementById("root");
if (container === null) {
  throw new Error("The #root element is missing from index.html.");
}

ReactDOM.createRoot(container).render(
  <React.StrictMode>
    {/*
      A render error unmounts the whole tree, which in a desktop window looks
      like the application hanging. The boundary turns that into a visible
      message instead of an empty window.
    */}
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
