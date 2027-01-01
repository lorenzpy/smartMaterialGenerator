<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Modified since 2027-01-01 for smartMaterialGenerator, see NOTICE.md -->

# Hosting the app

The app is a static website: `npm run build` in `web/` writes it to `web/dist`, all calculations
run in the visitor's browser. Nothing is published automatically from this repository.

Before you put it on a public website:

1. **Operator:** enter your name and address in `SITE_OPERATOR` in `web/src/brand.ts`. In Germany
   a public website needs an imprint. Check whether the privacy text in `web/src/ui/About.tsx`
   fits your host.
2. **Source:** if you changed the code, publish your version and set `SOURCE_URL` in the same file
   to it. The AGPL (section 13) gives every visitor a right to the source of the running version.
3. **License texts:** keep `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt`; the build copies them along.

For GitHub Pages, start the workflow "Deploy to GitHub Pages" by hand. Other hosts should send the
two headers in `web/public/_headers`, otherwise `coi-serviceworker.js` stands in for them.
