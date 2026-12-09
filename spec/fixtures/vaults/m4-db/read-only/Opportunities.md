---
id: m4-opportunities
kind: database
database: {
    "properties": [
      {
        "id": "company",
        "name": "Company",
        "type": "text"
      },
      {
        "id": "applied-date",
        "name": "Applied Date",
        "type": "date"
      },
      {
        "id": "company-tier",
        "name": "Company Tier",
        "type": "text"
      },
      {
        "id": "compensation-signal",
        "name": "Compensation Signal",
        "type": "text"
      },
      {
        "id": "date-found",
        "name": "Date Found",
        "type": "date"
      },
      {
        "id": "estimated-salary-range",
        "name": "Estimated Salary Range",
        "type": "text"
      },
      {
        "id": "europe-access-path",
        "name": "Europe Access Path",
        "type": "text"
      },
      {
        "id": "evidence-link",
        "name": "Evidence Link",
        "type": "url"
      },
      {
        "id": "evidence-status",
        "name": "Evidence Status",
        "type": "text"
      },
      {
        "id": "fit-score",
        "name": "Fit Score",
        "type": "number"
      },
      {
        "id": "follow-up-due",
        "name": "Follow-up Due",
        "type": "date"
      },
      {
        "id": "geography-fit",
        "name": "Geography Fit",
        "type": "text"
      },
      {
        "id": "job-post-date",
        "name": "Job Post Date",
        "type": "date"
      },
      {
        "id": "last-updated",
        "name": "Last Updated",
        "type": "date"
      },
      {
        "id": "location",
        "name": "Location",
        "type": "text"
      },
      {
        "id": "next-action",
        "name": "Next Action",
        "type": "text"
      },
      {
        "id": "next-action-date",
        "name": "Next Action Date",
        "type": "date"
      },
      {
        "id": "notes",
        "name": "Notes",
        "type": "text"
      },
      {
        "id": "pipeline-temperature",
        "name": "Pipeline Temperature",
        "type": "text"
      },
      {
        "id": "portfolio-angle",
        "name": "Portfolio Angle",
        "type": "text"
      },
      {
        "id": "posting-url",
        "name": "Posting URL",
        "type": "url"
      },
      {
        "id": "priority",
        "name": "Priority",
        "type": "select",
        "options": [
          {
            "id": "priority-high",
            "name": "High",
            "color": "gray"
          },
          {
            "id": "priority-medium",
            "name": "Medium",
            "color": "gray"
          },
          {
            "id": "priority-low",
            "name": "Low",
            "color": "gray"
          }
        ]
      },
      {
        "id": "rejection-analysis",
        "name": "Rejection Analysis",
        "type": "text"
      },
      {
        "id": "related-materials",
        "name": "Related Materials",
        "type": "text"
      },
      {
        "id": "resume-angle",
        "name": "Resume Angle",
        "type": "text"
      },
      {
        "id": "risks",
        "name": "Risks",
        "type": "text"
      },
      {
        "id": "role",
        "name": "Role",
        "type": "text"
      },
      {
        "id": "role-family",
        "name": "Role Family",
        "type": "text"
      },
      {
        "id": "source",
        "name": "Source",
        "type": "text"
      },
      {
        "id": "stage-detail",
        "name": "Stage Detail",
        "type": "text"
      },
      {
        "id": "status",
        "name": "Status",
        "type": "select",
        "options": [
          {
            "id": "status-researching",
            "name": "Researching",
            "color": "gray"
          },
          {
            "id": "status-applied",
            "name": "Applied",
            "color": "gray"
          },
          {
            "id": "status-interview",
            "name": "Interview",
            "color": "gray"
          },
          {
            "id": "status-offer",
            "name": "Offer",
            "color": "gray"
          },
          {
            "id": "status-closed",
            "name": "Closed",
            "color": "gray"
          }
        ]
      },
      {
        "id": "target-market",
        "name": "Target Market",
        "type": "text"
      },
      {
        "id": "visa-relocation-support",
        "name": "Visa / Relocation Support",
        "type": "text"
      },
      {
        "id": "work-mode",
        "name": "Work Mode",
        "type": "text"
      }
    ],
    "views": [
      {
        "id": "table",
        "name": "All opportunities",
        "type": "table"
      },
      {
        "id": "board",
        "name": "By status",
        "type": "board",
        "groupBy": "status"
      }
    ]
  }
---

Synthetic opportunity tracker database.

ÿ
