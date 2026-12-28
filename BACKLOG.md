# Backlog

- [x] **14. Price normal crafting bases.** Search by base type, normal rarity and item level without requiring modifiers. Verify both the Price Check tab and floating panel.
- [ ] **15. Load more Trade results.** Keep the remaining listing IDs and fetch the next page on request in batches of at most ten. Reset pagination on a new search or sort.
- [ ] **16. Run checks on pull requests.** Run locked workspace tests and the WASM frontend check. Exercise Windows onboarding with a temporary game folder on a Windows runner.
- [ ] **17. Make signed updates accessible to installed apps.** Choose a public release distribution location or another authorized update service. The current GitHub Releases endpoint is private, so the startup updater cannot fetch its manifest or packages. Existing installations must receive any endpoint change through a manual update.
- [ ] **18. Verify the update experience.** After the release endpoint is accessible, test a signed update and restart on macOS and Windows, including an offline check and an invalid signature.
