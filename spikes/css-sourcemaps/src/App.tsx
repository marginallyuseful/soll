import { PlainComponent } from "./PlainComponent";
import { ScssComponent } from "./ScssComponent";
import { ModuleComponent } from "./ModuleComponent";
import { TailwindComponent } from "./TailwindComponent";

export function App() {
  return (
    <div>
      <h1>CSS Sourcemap Spike</h1>
      <PlainComponent />
      <ScssComponent />
      <ModuleComponent />
      <TailwindComponent />
    </div>
  );
}
