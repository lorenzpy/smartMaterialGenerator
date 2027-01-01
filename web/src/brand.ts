// SPDX-License-Identifier: AGPL-3.0-only
// New file in smartMaterialGenerator (not part of upstream filaSim).

/** Identity of this program in one place. The AGPL (section 13) wants the source
 *  link to lead to the source of the version that is running: whoever hosts a
 *  changed version sets SOURCE_URL to their own repository. */
export const APP_NAME = "smartMaterialGenerator";
export const SOURCE_URL = "https://github.com/lorenzpy/smartMaterialGenerator";

/** The program this one is derived from. "filaSim" is a trademark of CNC Kitchen
 *  and appears only to name the origin and the file format. */
export const UPSTREAM_URL = "https://github.com/CNCKitchen/filaSim";

/** Operator of a public website, for the "About" page. Empty for local use.
 *  In Germany and elsewhere a public website needs an imprint with the
 *  operator's own name and address; fill this in before hosting the app. */
export const SITE_OPERATOR: string[] = [];

/** Project files: written as .smg, files from filaSim stay readable. */
export const PROJECT_APP = "smartMaterialGenerator";
export const PROJECT_EXT = ".smg";
export const READABLE_PROJECT_APPS = [PROJECT_APP, "filaSim"];
