// OWNER: ui-core.
import React from "react";
import ReactDOM from "react-dom/client";
import "./styles/tokens.css";
import "./components/common/common.css";
import "./App.css";
import { App } from "./App";
import { bootstrap } from "./store/eventLoop";

void bootstrap();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
