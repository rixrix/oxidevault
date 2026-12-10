# Local access smoke test

Use the Apple silicon development build. From the repository root, build the desktop and helpers, then open the synthetic vault.

```sh
cargo build --locked -p oxidevault-app -p oxidevault-cli -p oxidevault-native-host
target/debug/oxidevault fixtures/kdbx/interop-sample.kdbx
```

Use the fixture password `ov-fixture-password`. Select a synthetic entry, open **Vault → Local access**, enable it, and select **Pair terminal**. In a second terminal, run the following commands from the repository root.

```sh
cd fixtures/local-access
../../target/debug/oxidevault-cli check --offline
../../target/debug/oxidevault-cli pair
```

Compare the codes in the desktop and terminal, enter the matching code in the terminal, and allow the pair on the desktop. Choose this project folder in the desktop. Bind `demo_value` to the selected entry's Password field for **Run command**. Run the following commands from the fixture folder.

```sh
../../target/debug/oxidevault-cli check
../../target/debug/oxidevault-cli run -- /usr/bin/printenv APP_MODE
```

The first command should report `demo_value` as ready. With **Allow once**, the second should print `local` and exit successfully. With **Deny**, it should exit with code 4 and produce no child output. The demonstration leaves the synthetic token out of terminal output. Select **Disable** to close the endpoint.
