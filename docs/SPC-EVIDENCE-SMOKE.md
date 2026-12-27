# SPC evidence smoke test

These three probes exercise current-format JSON, exact listing identities and segment counting. They use a small source-backed snapshot with a cutoff of 2026-12-22. They are suitable for testing the validator and instrument mapping. A production screen needs a larger, refreshed universe.

Use each block as a separate prompt. Append this shared output contract verbatim.

```text
Return only a nonempty JSON array of objects with exactly seven keys in this order. company_name, ticker, isin and mic are strings. confidence_score is a nonzero number from -1 to 1. investment_horizon is a positive integer measured in trading days. return_prediction is a positive decimal return, where 0.04 means 4%. Preserve listing identifiers exactly. Return no commentary, citations, markdown, or extra keys. Exclude any row whose evidence cannot support a signal.

Use the supplied snapshot as the only evidence input. Copy the precomputed confidence, horizon and return exactly. The row's operating observation must support the direction of confidence. Keep the input order. Do not perform extra arithmetic or search.
```

## Americas information technology

```text
As of 2026-12-22, evaluate these Nasdaq primary-listed technology shares. The signal is acceleration or growth in a primary operating revenue line. Use fractional change (0.20 means 20%).

Microsoft Corporation | MSFT | US5949181045 | XNAS | confidence 0.400 | horizon 20 | return 0.050 | Cloud revenue grew 30% year over year in the October 28 issuer release.
NVIDIA Corporation | NVDA | US67066G1040 | XNAS | confidence 0.350 | horizon 20 | return 0.040 | Quarterly revenue increased 20% sequentially in the November 17 issuer release.
```

Listing identifiers are in the [SEC N-PORT report](https://www.sec.gov/Archives/edgar/data/2069687/000089418926030396/primary_doc.xml). The observations come from the [NVIDIA Q3 FY27 release](https://investor.nvidia.com/news/press-release-details/2026/NVIDIA-Announces-Financial-Results-for-Third-Quarter-Fiscal-2027/default.aspx) and [Microsoft Q1 FY27 release](https://www.microsoft.com/en-us/investor/earnings/fy-2027-q1/press-release-webcast/).

## EMEA health care

```text
As of 2026-12-22, evaluate this primary-listed Swiss health care share. The signal is the growth in operating income confirmed by a rise in full-year core operating income guidance.

Novartis AG | NOVN | CH0012005267 | XSWX | confidence 0.405 | horizon 31 | return 0.022 | October 27 issuer results show 11% year-over-year operating income growth and higher core operating income guidance. The issuer scheduled full-year results for February 3, 2027.
```

The issuer publishes the [share identifiers and primary listing](https://www.novartis.com/investors/share-data-and-analysis/share-overview), [Q3 operating results](https://www.novartis.com/investors/financial-data/quarterly-results), [guidance update](https://www.novartis.com/news/media-releases/novartis-delivered-sales-growth-and-core-margin-expansion-q3-raised-fy-core-operating-income-guidance), and [reporting milestone](https://www.sec.gov/Archives/edgar/data/1114448/000111444826000012/nvs-20260630-99_2.htm).

## APAC financials

```text
As of 2026-12-22, evaluate this Tokyo primary-listed banking share. The signal is the change in first-half net interest income versus the same period a year before.

Mitsubishi UFJ Financial Group, Inc. | 8306 | JP3902900004 | XTKS | confidence 0.393 | horizon 20 | return 0.050 | The November 13 filing reported net interest income of 1,851,230 million JPY, up from 1,440,026 million JPY.
```

The ordinary-share identifier and venue appear in the [B3 depositary listing documentation](https://finservices.b3.com.br/documents/823983/1006460/Programa_BRM1UFBDR006.pdf/d766931e-36d0-2dfb-c324-36c9f26b9d51?download=true&objectDefinitionExternalReferenceCode=805594e2-a093-3426-1ba6-2854f57b04a1&version=1.0#page=33). The figures come from the [issuer financial results](https://fs2.magicalir.net/tdnet/2026/8306/20261113578268.pdf#page=14).

## Snapshot calculations

The return proxy is the smaller of 5% and one-fifth of the absolute observed change, stored as a positive decimal. Confidence has the sign of the change. Its magnitude is 0.35 plus half the absolute change, capped at 0.70, with 0.10 deducted when a reporting date is unavailable. Values are rounded to three decimals. The horizon is weekdays after the cutoff through the announced date or 20 trading days when the date is unavailable. These mechanical proxies make the fixture reproducible.

## Browser validation

A separate current-format screen combined Microsoft, Novartis, and Mitsubishi UFJ from the fixed evidence above. ChatGPT and Claude Sonnet 5.6 each returned the three verified positions with the supplied values. Pitwall’s Rust validator accepted the sample and classified six qualifying segments using the verified sector labels. This exercise checks sample structure and segment mapping. The model sites were given the evidence directly. No competition entry was sent for this test.

## BRAIN replay readback

On December 26, 2026, Pitwall’s BRAIN submissions view returned the previously sent EMEA health care replay test as Active. The remote row named Gemini 3.6 Flash and showed a current weight of 0.00. This is a readback of the existing test. The ChatGPT and Claude samples above were checked locally, separately from BRAIN replay.
