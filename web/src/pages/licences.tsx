import { Page } from "../ui/ui";

export function LicencesPage() {
  return (
    <Page title="Licences">
      <h2>This software</h2>
      <p>Released under the MIT + NO CLAUDE licence (MITNC-1.0).</p>
      <h2>Chart engine</h2>
      <p>
        Charts are rendered by our own native HTML5 Canvas / GPU chart engine
        with zero third-party charting dependencies.
      </p>
      <h2>Fonts</h2>
      <p>Fraunces, Schibsted Grotesk and Shantell Sans are released under the SIL Open Font License 1.1.</p>
    </Page>
  );
}
