# Distribution inventory

The reference root package declares Apache-2.0 and its LICENSE contains the full Apache 2.0 text. The February and October references have identical root LICENSE files. Neither tag has a root NOTICE. Keep the included license and origin notice with translated protocol logic, upstream text and the original frontend. Identify modified files when redistributing derived source.

The optional legacy frontend directly includes IBM Plex Sans and JetBrains Mono through Fontsource and uses separately licensed JavaScript dependencies. A release containing the frontend must carry the font licenses, production dependency licenses and notices emitted by the upstream build. Inventory from the locked packages actually distributed. The upstream root license alone is insufficient for those assets. The vendor firmware and AI model are owner-installed components outside the bundle.

The legacy UI archive includes the upstream LICENSE and NOTICE inventory, the notices emitted beside the bundled JavaScript, a compressed archive of npm package notices and a separate compressed archive of notices for the locked normal dependencies of both static Rust executables. The Rust archive records package name, version, source repository and license expression beside each package's distributed license files. Use `just legacy-ui` to regenerate the upstream artifact. The default `just ui` build collects React, Radix, Inter, Space Grotesk and other production package notices from its own lockfile. It includes the project NOTICE, the Apache-2.0 text for the reference-derived protocol and the Rust dependency notices with the installation.

## Public distribution

The top-level LICENSE is Apache-2.0. Workspace crates inherit its SPDX expression. Translated packet handling, settings, map processing and discovery have been modified for this implementation. NOTICE identifies both source revisions and the changes. Third-party materials retain their original licenses.

The production npm inventory is generated from every non-development entry of the lockfile during UI packaging. Each entry must declare an allowed license and supply its notice text. React, React DOM and Radix use MIT. The two bundled font families use OFL-1.1. Tailwind and PostCSS are build tools. The build keeps all runtime notices in licenses/frontend.txt, and compressed Rust notices in licenses/rust-dependencies.tar.gz. The Apache-licensed crates mqttbytes, battalion-rumqttc and the dual-licensed asn1-rs-impl omit the standard text from their published archives. The inventory includes the Apache text and package origin metadata for these exact versions.

The UI's icons and Canvas drawing code are project sources. The design review images are offline renders of the bundled design sources using synthetic geometry. The map carrier is the Apache-2.0 asset `backend/lib/res/valetudo_home_assistant_mqtt_wrapper.png` from the pinned Valetudo checkout, byte-for-byte identical and used for the upstream camera compatibility contract. It carries no household map. There are no vendor executables, firmware blobs, product photos or device credentials in the export. Generate both machine-readable inventories with `just sbom`.

| Locked production npm package | Version | License |
| --- | --- | --- |
| @fontsource/inter | 5.2.8 | OFL-1.1 |
| @fontsource/space-grotesk | 5.2.8 | OFL-1.1 |
| @radix-ui/primitive | 1.1.3 | MIT |
| @radix-ui/react-compose-refs | 1.1.2 | MIT |
| @radix-ui/react-context | 1.1.2 | MIT |
| @radix-ui/react-dialog | 1.1.15 | MIT |
| @radix-ui/react-dismissable-layer | 1.1.11 | MIT |
| @radix-ui/react-focus-guards | 1.1.3 | MIT |
| @radix-ui/react-focus-scope | 1.1.7 | MIT |
| @radix-ui/react-id | 1.1.1 | MIT |
| @radix-ui/react-portal | 1.1.9 | MIT |
| @radix-ui/react-presence | 1.1.5 | MIT |
| @radix-ui/react-primitive | 2.1.3 | MIT |
| @radix-ui/react-slot | 1.2.3 | MIT |
| @radix-ui/react-use-callback-ref | 1.1.1 | MIT |
| @radix-ui/react-use-controllable-state | 1.2.2 | MIT |
| @radix-ui/react-use-effect-event | 0.0.2 | MIT |
| @radix-ui/react-use-escape-keydown | 1.1.1 | MIT |
| @radix-ui/react-use-layout-effect | 1.1.1 | MIT |
| @types/prop-types | 15.7.15 | MIT |
| @types/react | 18.3.12 | MIT |
| @types/react-dom | 18.3.1 | MIT |
| aria-hidden | 1.2.6 | MIT |
| csstype | 3.2.4 | MIT |
| detect-node-es | 1.1.0 | MIT |
| get-nonce | 1.0.1 | MIT |
| js-tokens | 4.0.0 | MIT |
| loose-envify | 1.4.0 | MIT |
| react | 18.3.1 | MIT |
| react-dom | 18.3.1 | MIT |
| react-remove-scroll | 2.7.2 | MIT |
| react-remove-scroll-bar | 2.3.8 | MIT |
| react-style-singleton | 2.2.3 | MIT |
| scheduler | 0.23.2 | MIT |
| tslib | 2.9.1 | 0BSD |
| use-callback-ref | 1.3.3 | MIT |
| use-sidecar | 1.1.3 | MIT |

## Modified Valetudo adaptations

The packet, map, settings and discovery implementations already carried source headers. The following files also implement the protocol, capability, map, identity and Home Assistant behavior attributed in NOTICE.

- `crates/driver/src/identity.rs`
- `crates/driver-j15/src/robot/mod.rs`
- `crates/driver-j15/src/robot/maps.rs`
- `crates/driver-j15/src/robot/timers.rs`
- `crates/service/src/map.rs`
- `crates/service/src/commands.rs`
- `crates/service/src/status.rs`
- `crates/service/src/mqtt.rs`
- `crates/driver-j15/src/lib.rs` (status topics moved from the service)
- `crates/driver-j15/src/cloud.rs`
- `crates/driver-j15/src/http.rs`
- `crates/driver-j15/src/obstacles.rs`
- `crates/driver-j15/src/sim_settings.rs`

zoo-ids 2.0.7 identifies Bryan Lee as author and ISC as its license in package.json. Its published npm archive omits a standalone license text and copyright year.
