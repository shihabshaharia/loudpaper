// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

// Reads words, one per line, and prints those the Mac's spelling checker knows as English. Used by build.py.
import AppKit
let checker = NSSpellChecker.shared
while let word = readLine() {
    let wrong = checker.checkSpelling(of: word, startingAt: 0, language: "en", wrap: false, inSpellDocumentWithTag: 0, wordCount: nil)
    if wrong.length == 0 { print(word) }
}
