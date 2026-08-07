import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";

// A hardware controller should not double-run mount effects in development:
// React StrictMode would issue two model queries whenever the window opens.
createRoot(document.getElementById("root")!).render(<App />);
