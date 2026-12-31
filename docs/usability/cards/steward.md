# Publish a microscopy workflow

Your team needs a reusable process in **MICROSCOPY**. Use the supplied BAM
metadata model and publish a process called **Microscopy survey** without
writing code. Researchers carry out both steps.

1. Acquire a scanning electron microscopy image. The output is a
   **EXPERIMENTAL_STEP.SEM** record. Require **Image Size X** on that record.
2. Assemble an image series after acquisition. Use the first step's output
   as input and produce an **EXPERIMENTAL_STEP.IMAGE_SERIES** record. Require
   **Number of images recorded** on the output.

Tell the facilitator when the process has been published.
