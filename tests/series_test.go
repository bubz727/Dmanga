package tests

import (
	"testing"

	"dmanga/internal/core"
	"dmanga/internal/parser"
)

func TestWeebCentralIsSeriesURL(t *testing.T) {
	wc := parser.NewWeebCentral()

	seriesURLs := []string{
		"https://weebcentral.com/series/01J76XY78V6E69D8C61TNGF4E8/Star-Embracing-Swordmaster",
		"https://weebcentral.com/series/01J76XY78V6E69D8C61TNGF4E8",
	}

	for _, u := range seriesURLs {
		if !wc.IsSeriesURL(u) {
			t.Errorf("expected IsSeriesURL to be true for %s", u)
		}
	}

	chapterURLs := []string{
		"https://weebcentral.com/chapters/01M5DR493EHYY89H1S8B8GY0EG",
		"https://weebcentral.com/chapters/01M5DR493EHYY89H1S8B8GY0EG/images",
	}

	for _, u := range chapterURLs {
		if wc.IsSeriesURL(u) {
			t.Errorf("expected IsSeriesURL to be false for chapter URL %s", u)
		}
	}
}

func TestSeriesFilterWorkflow(t *testing.T) {
	series := &core.Series{
		Title: "Solo Leveling",
		URL:   "https://weebcentral.com/series/example",
		Chapters: []core.ChapterItem{
			{Number: 1, Title: "Chapter 1", URL: "https://weebcentral.com/chapters/1", IsLocked: false},
			{Number: 2, Title: "Chapter 2", URL: "https://weebcentral.com/chapters/2", IsLocked: false},
			{Number: 3, Title: "Chapter 3", URL: "https://weebcentral.com/chapters/3", IsLocked: true}, // Locked!
			{Number: 4, Title: "Chapter 4", URL: "https://weebcentral.com/chapters/4", IsLocked: false},
			{Number: 5, Title: "Chapter 5", URL: "https://weebcentral.com/chapters/5", IsLocked: true}, // Locked!
			{Number: 6, Title: "Chapter 6", URL: "https://weebcentral.com/chapters/6", IsLocked: false},
		},
	}

	// 1. By default, locked chapters (Ch 3, Ch 5) are excluded
	freeChaps := core.FilterChapters(series.Chapters, core.FilterOptions{})
	if len(freeChaps) != 4 {
		t.Fatalf("expected 4 free chapters, got %d", len(freeChaps))
	}
	for _, ch := range freeChaps {
		if ch.IsLocked {
			t.Errorf("locked chapter %s found in default filter", ch.Title)
		}
	}

	// 2. Filter with range 2-5 (free: 2, 4)
	rangeChaps := core.FilterChapters(series.Chapters, core.FilterOptions{Range: "2-5"})
	if len(rangeChaps) != 2 {
		t.Fatalf("expected 2 free chapters in range 2-5, got %d", len(rangeChaps))
	}
	if rangeChaps[0].Number != 2 || rangeChaps[1].Number != 4 {
		t.Errorf("unexpected range chapters: %+v", rangeChaps)
	}

	// 3. Filter with latest 2 (free: 4, 6)
	latestChaps := core.FilterChapters(series.Chapters, core.FilterOptions{Latest: 2})
	if len(latestChaps) != 2 {
		t.Fatalf("expected 2 latest chapters, got %d", len(latestChaps))
	}
	if latestChaps[0].Number != 4 || latestChaps[1].Number != 6 {
		t.Errorf("unexpected latest chapters: %+v", latestChaps)
	}

	// 4. Include locked with range
	lockedIncluded := core.FilterChapters(series.Chapters, core.FilterOptions{Range: "2-5", IncludeLocked: true})
	if len(lockedIncluded) != 4 {
		t.Fatalf("expected 4 chapters (including locked), got %d", len(lockedIncluded))
	}
}
