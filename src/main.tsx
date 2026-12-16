// Entry: the UI itself is the literal Space design in index.html;
// App.tsx is the Rust bridge that wires it to the backend.
import { initBridge } from "./App";

void initBridge();
