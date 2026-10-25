package core

import (
	"fmt"
	"math"
	"sort"
	"strconv"
	"strings"
)

// FilterOptions specifies rules for filtering and sorting a chapter list.
type FilterOptions struct {
	Range         string // e.g. "1-20", "50+", "10,12,15", "5"
	Latest        int    // take the N most recent chapters
	Reverse       bool   // reverse the final chapter order (newest first)
	IncludeLocked bool   // if true, keeps chapters marked as IsLocked == true
}

// SortChapters sorts a slice of ChapterItem in-place.
// If reverse is false, sorts ascending by Number.
// If reverse is true, sorts descending by Number.
// Items with equal numbers maintain their relative appearance order (stable sort).
func SortChapters(chapters []ChapterItem, reverse bool) {
	sort.SliceStable(chapters, func(i, j int) bool {
		if reverse {
			return chapters[i].Number > chapters[j].Number
		}
		return chapters[i].Number < chapters[j].Number
	})
}

type rangeRule struct {
	min float64
	max float64
}

// ParseRange parses a range expression into a predicate function that tests whether
// a chapter number falls within the specified range.
// Supported syntax:
// - "1-20" : between 1 and 20 inclusive
// - "50+"  : 50 and above
// - "-10"  : up to 10 inclusive
// - "5"    : exact chapter 5
// - Multiple segments separated by comma: "1-10, 15, 20+"
func ParseRange(rangeStr string) (func(float64) bool, error) {
	trimmed := strings.TrimSpace(rangeStr)
	if trimmed == "" {
		return func(n float64) bool { return true }, nil
	}

	parts := strings.Split(trimmed, ",")
	var rules []rangeRule

	for _, part := range parts {
		p := strings.TrimSpace(part)
		if p == "" {
			continue
		}

		// Case 1: Open-ended upper bound (e.g. "50+")
		if strings.HasSuffix(p, "+") {
			valStr := strings.TrimSpace(strings.TrimSuffix(p, "+"))
			minVal, err := strconv.ParseFloat(valStr, 64)
			if err == nil {
				rules = append(rules, rangeRule{min: minVal, max: math.MaxFloat64})
			}
			continue
		}

		// Case 2: Open-ended lower bound (e.g. "-10")
		if strings.HasPrefix(p, "-") {
			valStr := strings.TrimSpace(strings.TrimPrefix(p, "-"))
			maxVal, err := strconv.ParseFloat(valStr, 64)
			if err == nil {
				rules = append(rules, rangeRule{min: 0, max: maxVal})
			}
			continue
		}

		// Case 3: Interval (e.g. "1-20" or "1:20")
		if dashIdx := strings.Index(p, "-"); dashIdx > 0 {
			minStr := strings.TrimSpace(p[:dashIdx])
			maxStr := strings.TrimSpace(p[dashIdx+1:])
			minVal, err1 := strconv.ParseFloat(minStr, 64)
			maxVal, err2 := strconv.ParseFloat(maxStr, 64)
			if err1 == nil && err2 == nil {
				if minVal > maxVal {
					minVal, maxVal = maxVal, minVal
				}
				rules = append(rules, rangeRule{min: minVal, max: maxVal})
			}
			continue
		}

		// Case 4: Single exact chapter (e.g. "5" or "14.5")
		if val, err := strconv.ParseFloat(p, 64); err == nil {
			rules = append(rules, rangeRule{min: val, max: val})
		}
	}

	if len(rules) == 0 {
		return nil, fmt.Errorf("invalid range expression: %s", rangeStr)
	}

	return func(n float64) bool {
		if n < 0 {
			return false
		}
		for _, r := range rules {
			if r.min == r.max {
				if math.Abs(n-r.min) < 1e-5 {
					return true
				}
			} else if n >= r.min && n <= r.max {
				return true
			}
		}
		return false
	}, nil
}

// FilterChapters filters and sorts a chapter slice according to the provided FilterOptions.
func FilterChapters(chapters []ChapterItem, opts FilterOptions) []ChapterItem {
	if len(chapters) == 0 {
		return nil
	}

	// 1. Drop locked chapters by default unless IncludeLocked is true
	var result []ChapterItem
	for _, ch := range chapters {
		if ch.IsLocked && !opts.IncludeLocked {
			continue
		}
		result = append(result, ch)
	}

	if len(result) == 0 {
		return result
	}

	// 2. Sort ascending by default to establish consistent chronological order
	SortChapters(result, false)

	// 3. Apply range filter if provided
	if strings.TrimSpace(opts.Range) != "" {
		matcher, err := ParseRange(opts.Range)
		if err == nil && matcher != nil {
			var inRange []ChapterItem
			for _, ch := range result {
				if matcher(ch.Number) {
					inRange = append(inRange, ch)
				}
			}
			result = inRange
		}
	}

	// 4. Apply latest filter (takes last N items of ascending sorted chapters)
	if opts.Latest > 0 && opts.Latest < len(result) {
		result = result[len(result)-opts.Latest:]
	}

	// 5. Apply reverse order if requested
	if opts.Reverse {
		for i, j := 0, len(result)-1; i < j; i, j = i+1, j-1 {
			result[i], result[j] = result[j], result[i]
		}
	}

	return result
}
