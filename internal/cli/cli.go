package cli

import (
	"bufio"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"strings"

	"dmanga/internal/core"
	"dmanga/internal/downloader"
	"dmanga/internal/fetcher"
	"dmanga/internal/utils"
)

// Run executes the CLI command workflow based on provided args
func Run(args []string) {
	if len(args) >= 2 {
		arg := strings.ToLower(args[1])

		// Mode 1: LIST SUPPORTED PARSERS (-l, --list, list, parsers)
		if arg == "-l" || arg == "--list" || arg == "list" || arg == "-p" || arg == "--parsers" || arg == "parsers" {
			ShowSupportedParsers()
			return
		}

		// Mode 2: VERSION (-v, --version, version)
		if arg == "-v" || arg == "--version" || arg == "version" {
			if len(args) >= 3 && (strings.ToLower(args[2]) == "--verbose" || strings.ToLower(args[2]) == "-v") {
				ShowVerboseVersion()
				return
			}
			ShowVersion()
			return
		}

		// Mode 3: HELP (-h, --help, help)
		if arg == "-h" || arg == "--help" || arg == "help" {
			ShowHelp()
			return
		}

		// Mode 4: CHECK UPDATE (--check-update, check-update)
		if arg == "--check-update" || arg == "check-update" {
			CheckUpdateExplicit()
			return
		}

		// Mode 5: SELF-UPDATE (update, --update)
		if arg == "update" || arg == "--update" {
			if len(args) >= 3 && (strings.ToLower(args[2]) == "--check" || strings.ToLower(args[2]) == "-c" || strings.ToLower(args[2]) == "check") {
				CheckUpdateExplicit()
				return
			}
			ExecuteSelfUpdate()
			return
		}

		// Mode 6: DIAGNOSTIC TEST MODE (-t or --test)
		if arg == "-t" || arg == "--test" {
			testURL := ""
			if len(args) >= 3 {
				testURL = args[2]
			} else {
				fmt.Print("Enter URL to test: ")
				scanner := bufio.NewScanner(os.Stdin)
				if scanner.Scan() {
					testURL = strings.TrimSpace(scanner.Text())
				}
			}
			RunDiagnosticTest(testURL)
			return
		}
	}

	// Mode 4: NORMAL DOWNLOAD MODE
	fmt.Println()

	targetDir, err := os.Getwd()
	if err != nil {
		fmt.Printf("[!] Failed to get current working directory: %v\n", err)
		return
	}
	fmt.Printf("[*] Save directory: %s\n\n", targetDir)

	hasFolderFlag := HasFolderFlag(args...)
	noCheck := HasNoUpdateCheckFlag(args...)
	force := HasForceFlag(args...)
	concurrencyVal, concurrencyFound := ParseConcurrencyFlag(args...)
	prefetchVal, prefetchFound := ParsePrefetchFlag(args...)
	rangeVal, _ := ParseRangeFlag(args...)
	latestVal, _ := ParseLatestFlag(args...)
	reverse := HasReverseFlag(args...)
	includeLocked := HasIncludeLockedFlag(args...)
	updateCh := StartPassiveUpdateCheck(noCheck)

	rawInput := ""
	if len(args) > 1 {
		rawInput = strings.Join(args[1:], " ")
	}

	urls := ParseInputURLs(rawInput)
	if len(urls) == 0 {
		fmt.Print("Enter Chapter URL: ")
		scanner := bufio.NewScanner(os.Stdin)
		if scanner.Scan() {
			promptInput := strings.TrimSpace(scanner.Text())
			if HasFolderFlag(promptInput) {
				hasFolderFlag = true
			}
			if HasNoUpdateCheckFlag(promptInput) {
				noCheck = true
			}
			if HasForceFlag(promptInput) {
				force = true
			}
			if !concurrencyFound {
				concurrencyVal, concurrencyFound = ParseConcurrencyFlag(promptInput)
			}
			if !prefetchFound {
				prefetchVal, prefetchFound = ParsePrefetchFlag(promptInput)
			}
			if r, found := ParseRangeFlag(promptInput); found {
				rangeVal = r
			}
			if l, found := ParseLatestFlag(promptInput); found {
				latestVal = l
			}
			if HasReverseFlag(promptInput) {
				reverse = true
			}
			if HasIncludeLockedFlag(promptInput) {
				includeLocked = true
			}
			urls = ParseInputURLs(promptInput)
		}
	}

	if len(urls) == 0 {
		fmt.Println("[!] No valid chapter URL provided.")
		return
	}

	concurrency, concurrencyWarn := ResolveConcurrency(concurrencyVal, concurrencyFound)
	if concurrencyWarn != "" {
		fmt.Printf("[!] %s\n", concurrencyWarn)
	}

	prefetch, prefetchWarn := ResolvePrefetch(prefetchVal, prefetchFound)
	if prefetchWarn != "" {
		fmt.Printf("[!] %s\n", prefetchWarn)
	}

	// Series URL detection (when a single URL is provided and its parser supports SeriesParser)
	if len(urls) == 1 {
		target0 := resolveTarget(urls[0])
		if target0.Err == nil && target0.Parser != nil {
			if sp, ok := target0.Parser.(core.SeriesParser); ok && sp.IsSeriesURL(urls[0]) {
				handleSeries(urls[0], sp, targetDir, concurrency, prefetch, force, reverse, includeLocked, rangeVal, latestVal)
				select {
				case info := <-updateCh:
					PrintUpdateBanner(info)
				default:
				}
				return
			}
		}
	}

	isMulti := len(urls) > 1
	createFolder := isMulti || hasFolderFlag
	if isMulti {
		fmt.Printf("[+] Multi-Link Mode Detected (%d Chapters)\n\n", len(urls))
	} else if hasFolderFlag {
		fmt.Printf("[+] Subfolder Mode Enabled (-f)\n\n")
	}

	downloadChapters(urls, nil, targetDir, createFolder, concurrency, prefetch, force)

	// Display update banner if passive check completed before exit
	select {
	case info := <-updateCh:
		PrintUpdateBanner(info)
	default:
	}
}

// handleSeries manages the complete workflow for downloading an entire series
func handleSeries(
	seriesURL string,
	sp core.SeriesParser,
	targetDir string,
	concurrency, prefetch int,
	force, reverse, includeLocked bool,
	rangeVal string,
	latestVal int,
) {
	fmt.Printf("[+] Series URL Detected: %s\n", seriesURL)
	fmt.Println("[*] Fetching series information & chapter list...")
	series, err := sp.GetSeries(seriesURL)
	if err != nil {
		fmt.Printf("[!] Failed to fetch series: %v\n", err)
		return
	}

	totalChaps := len(series.Chapters)
	if totalChaps == 0 {
		fmt.Println("[!] No chapters found for this series.")
		return
	}

	lockedCount := 0
	for _, ch := range series.Chapters {
		if ch.IsLocked {
			lockedCount++
		}
	}
	freeCount := totalChaps - lockedCount

	fmt.Printf("[+] Series Title: %s\n", series.Title)
	fmt.Printf("[+] Total Chapters: %d (%d free, %d locked)\n", totalChaps, freeCount, lockedCount)

	filterOpts := core.FilterOptions{
		Range:         rangeVal,
		Latest:        latestVal,
		Reverse:       reverse,
		IncludeLocked: includeLocked,
	}
	filteredChapters := core.FilterChapters(series.Chapters, filterOpts)

	if !includeLocked && lockedCount > 0 {
		fmt.Printf("[*] Skipping %d locked chapters (use --include-locked to download anyway)\n", lockedCount)
	}

	if len(filteredChapters) == 0 {
		fmt.Println("[!] No chapters match the specified filter/criteria.")
		return
	}

	fmt.Printf("[*] Preparing download for %d chapters...\n\n", len(filteredChapters))

	seriesFolderName := utils.SanitizeFolderName(series.Title)
	if seriesFolderName == "" {
		seriesFolderName = "Series"
	}
	seriesDir := filepath.Join(targetDir, seriesFolderName)
	if err := os.MkdirAll(seriesDir, 0755); err != nil {
		fmt.Printf("[!] Failed to create series folder '%s': %v\n", seriesDir, err)
		return
	}

	chapterURLs := make([]string, len(filteredChapters))
	for i, ch := range filteredChapters {
		chapterURLs[i] = ch.URL
	}

	// For a series, chapters are always saved in dedicated subfolders inside the series folder
	downloadChapters(chapterURLs, filteredChapters, seriesDir, true, concurrency, prefetch, force)
}

// downloadChapters executes the prefetch and download loop for a slice of chapter URLs
func downloadChapters(
	urls []string,
	chapterMeta []core.ChapterItem,
	baseDir string,
	createFolder bool,
	concurrency, prefetch int,
	force bool,
) {
	isMulti := len(urls) > 1
	usedFolders := make(map[string]int)

	targets := make([]ChapterTarget, len(urls))
	for i, u := range urls {
		targets[i] = resolveTarget(u)
	}
	pf := NewPrefetcher(targets, prefetch, nil)
	defer pf.Close()

	for idx, chapterURL := range urls {
		if fetcher.Context().Err() != nil {
			fmt.Println("\n[!] Interrupted by user. Remaining chapters were skipped.")
			break
		}
		target := targets[idx]
		if target.Err != nil {
			if errors.Is(target.Err, errInvalidURL) {
				fmt.Printf("[!] [%d/%d] Invalid URL format: %s\n\n", idx+1, len(urls), chapterURL)
			} else {
				fmt.Printf("[!] [%d/%d] %v\n\n", idx+1, len(urls), target.Err)
			}
			continue
		}
		parsedURL := &url.URL{Host: target.Host}
		p := target.Parser

		if isMulti {
			fmt.Println()
			fmt.Printf("[%d/%d] Processing Chapter: %s\n", idx+1, len(urls), chapterURL)
			fmt.Printf("[+] Parser: %s\n", p.Name())
		} else {
			fmt.Printf("[+] Using Parser: %s\n", p.Name())
		}

		fmt.Println("[*] Fetching chapter information & image URLs...")
		chap, err := pf.Get(idx)
		if err != nil {
			fmt.Printf("[!] Failed to extract chapter: %v\n\n", err)
			continue
		}

		// This host is now known to work (any Cloudflare solve already happened in the foreground),
		// so upcoming chapters can have their metadata fetched while this one downloads.
		pf.MarkWarmed(target.Host)
		pf.Kick(idx)

		imageURLs := chap.Images
		total := len(imageURLs)
		if total == 0 {
			fmt.Println("[!] No images found.")
			continue
		}

		title := chap.Title
		if title == "" && idx < len(chapterMeta) {
			title = chapterMeta[idx].Title
		}
		if title != "" {
			fmt.Printf("[+] Chapter: %s\n", title)
		}

		// Determine destination folder
		saveDir := baseDir
		if createFolder {
			folderName := title
			if folderName == "" {
				folderName = fmt.Sprintf("Ch %d", idx+1)
			}
			if idx < len(chapterMeta) && chapterMeta[idx].IsLocked {
				folderName = fmt.Sprintf("[LOCKED] %s", folderName)
			}

			folderName = utils.SanitizeFolderName(folderName)

			// Prevent duplicate folder collisions
			key := strings.ToLower(folderName)
			if count, exists := usedFolders[key]; exists {
				usedFolders[key] = count + 1
				folderName = fmt.Sprintf("%s (%d)", folderName, count+1)
			} else {
				usedFolders[key] = 1
			}

			saveDir = filepath.Join(baseDir, folderName)
			if err := os.MkdirAll(saveDir, 0755); err != nil {
				fmt.Printf("[!] Failed to create folder '%s': %v\n\n", saveDir, err)
				continue
			}
			fmt.Printf("[+] Target Folder: %s\n", folderName)
		}

		fmt.Printf("[+] Found %d images. Starting download...\n\n", total)
		downloader.DownloadAll(imageURLs, saveDir, parsedURL.Host, p, downloader.Options{Concurrency: concurrency, Force: force})

		if isMulti {
			fmt.Printf("\n[OK] [%d/%d] Chapter download complete!\n\n", idx+1, len(urls))
		} else {
			fmt.Println("\n[OK] All images saved successfully.")
		}
	}

	if isMulti {
		fmt.Println()
		fmt.Println("Downloads Finished.")
	}
}
