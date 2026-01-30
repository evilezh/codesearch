class ExampleModel:
    def __init__(self, value: int):
        self.value = value

async def async_worker(job_id: str) -> str:
    return job_id
