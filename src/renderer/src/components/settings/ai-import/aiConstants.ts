interface UniversalImportSource {
  id: string;
  name: string;
  kind: 'browser' | 'vault';
  summaryKey: string;
}

export const UNIVERSAL_IMPORT_SOURCES: ReadonlyArray<UniversalImportSource> = [
  { id: 'zen', name: 'Zen', kind: 'browser', summaryKey: 'importer.sourceZen' },
  { id: 'arc', name: 'Arc', kind: 'browser', summaryKey: 'importer.sourceArc' },
  { id: 'ardia', name: 'Ardia', kind: 'browser', summaryKey: 'importer.sourceArdia' },
  { id: 'compass', name: 'Compass', kind: 'browser', summaryKey: 'importer.sourceCompass' },
  { id: 'bitwarden', name: 'Bitwarden', kind: 'vault', summaryKey: 'importer.sourceBitwarden' },
  { id: '1password', name: '1Password', kind: 'vault', summaryKey: 'importer.source1Password' },
  { id: 'keepass', name: 'KeePass', kind: 'vault', summaryKey: 'importer.sourceKeePass' },
];
